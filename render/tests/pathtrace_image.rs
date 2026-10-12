#![cfg(feature = "pathtrace")]
use render::pathtrace::tracer::TraceImage;
use std::{cell::Cell, mem::size_of};

fn image() -> TraceImage {
    TraceImage {
        shadow_catcher: None,
        width: 2,
        height: 1,
        epoch: 7,
        pixels: vec![[0.4, 0.2, 0.1, 0.5]; 2],
        samples: vec![4; 2],
        albedo: Some(vec![[0.2; 3]; 3]),
        normals: Some(vec![[0., 0., 1.]; 1]),
        invalid_samples: 0,
        diagnostics: Default::default(),
        debug_mode: 0,
        background_mode: 4,
    }
}
#[test]
fn layout_distinguishes_readback_clone_and_retained_capacities() {
    assert_eq!(
        TraceImage::readback_layout_bytes(2, 1, 0).unwrap(),
        size_of::<TraceImage>() + 88
    );
    assert_eq!(
        TraceImage::readback_layout_bytes(2, 1, 1).unwrap(),
        size_of::<TraceImage>() + 40
    );
    for (w, h) in [(0, 1), (1, 0), (u32::MAX, u32::MAX), (4097, 4096)] {
        assert!(TraceImage::readback_layout_bytes(w, h, 0).is_err());
    }
    let mut image = image();
    let clone = image.cloned_layout_bytes().unwrap();
    assert_eq!(clone, size_of::<TraceImage>() + 2 * 20 + 4 * 12);
    image.pixels.reserve_exact(19);
    image.normals.as_mut().unwrap().reserve_exact(13);
    assert_eq!(image.cloned_layout_bytes().unwrap(), clone);
    let actual = size_of::<TraceImage>()
        + image.pixels.capacity() * 16
        + image.samples.capacity() * 4
        + image.albedo.as_ref().unwrap().capacity() * 12
        + image.normals.as_ref().unwrap().capacity() * 12;
    assert_eq!(image.retained_layout_bytes().unwrap(), actual);
    assert!(actual > clone);
}
#[test]
fn tone_map_admission_rejection_and_guard_lifetime() {
    let image = image();
    let requested = Cell::new(0);
    let rejected = image.tone_mapped_rgba8_admitted::<()>(0., |n| {
        requested.set(n);
        Err("rejected before copy".into())
    });
    assert_eq!(rejected.unwrap_err(), "rejected before copy");
    assert_eq!(requested.get(), size_of::<Vec<u8>>() + 8);
    struct Guard<'a>(&'a Cell<bool>);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    let dropped = Cell::new(false);
    let output = image
        .tone_mapped_rgba8_admitted(0., |_| Ok(Guard(&dropped)))
        .unwrap();
    assert_eq!(output.0, image.tone_mapped_rgba8(0.));
    assert!(!dropped.get());
    drop(output);
    assert!(dropped.get());
}

#[test]
fn receiver_composition_keeps_foreground_tone_map_separate_and_checks_statistics() {
    use render::pathtrace::tracer::validate_catcher_mean;
    let mut image = image();
    image.albedo = None;
    image.normals = None;
    image.shadow_catcher = Some(vec![[2., 1., 0.5]; 2]);
    let rgba = image.tone_mapped_rgba8(0.);
    assert_eq!(rgba[3], 191, "object .5 + shadow .25 = alpha .75");
    let ordinary = {
        let mut ordinary = image.clone();
        ordinary.shadow_catcher = None;
        ordinary.tone_mapped_rgba8(0.)
    };
    assert!(
        rgba[0] < ordinary[0],
        "straight RGB represents black shadow alpha"
    );
    let stats = image.shadow_catcher.as_ref().unwrap().clone();
    image.shadow_catcher = Some(vec![[0., 0., 0.5]; 2]);
    assert_eq!(
        image.tone_mapped_rgba8(0.),
        ordinary,
        "no light cannot produce dark shadow"
    );
    image.shadow_catcher = Some(stats);
    assert_eq!(
        image.cloned_layout_bytes().unwrap(),
        size_of::<TraceImage>() + 2 * 32
    );
    assert_eq!(
        TraceImage::readback_layout_bytes_with_catcher(2, 1, 0, true).unwrap(),
        size_of::<TraceImage>() + 112
    );
    for bad in [
        [f32::NAN, 0., 0.],
        [1., 2., 0.],
        [1., 0., 0.51],
        [-1., 0., 0.],
    ] {
        assert!(validate_catcher_mean(bad, 0.5).is_err());
    }
    image.shadow_catcher = Some(vec![[1., 2., 0.5]; 2]);
    let requested = Cell::new(false);
    assert!(
        image
            .tone_mapped_rgba8_admitted(0., |_| {
                requested.set(true);
                Ok(())
            })
            .is_err()
    );
    assert!(
        !requested.get(),
        "invalid stats rejected before output allocation"
    );
}

#[test]
fn output_only_profiles_preserve_raw_alpha_and_reject_invalid_before_admission() {
    use cell_3d::render_recipe::RecipeDisplayProfile;
    let mut frame = image();
    let before = frame.clone();
    let mapped = frame
        .tone_mapped_rgba8_profile_admitted::<()>(
            0.,
            RecipeDisplayProfile::NarkowiczFit,
            |_| Ok(()),
        )
        .unwrap()
        .0;
    let linear = frame
        .tone_mapped_rgba8_profile_admitted::<()>(0., RecipeDisplayProfile::LinearClamp, |_| Ok(()))
        .unwrap()
        .0;
    assert_ne!(mapped, linear);
    assert_eq!(mapped[3], linear[3]);
    assert_eq!(frame.pixels, before.pixels);
    assert_eq!(frame.samples, before.samples);
    assert_eq!(frame.albedo, before.albedo);
    assert_eq!(frame.normals, before.normals);
    for ev in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            frame
                .tone_mapped_rgba8_profile_admitted::<()>(
                    ev,
                    RecipeDisplayProfile::default(),
                    |_| panic!("invalid EV must precede allocation")
                )
                .is_err()
        );
    }
    frame.pixels[0][0] = f32::INFINITY;
    assert!(
        frame
            .tone_mapped_rgba8_profile_admitted::<()>(
                0.,
                RecipeDisplayProfile::default(),
                |_| panic!("invalid HDR must precede allocation")
            )
            .is_err()
    );
}
