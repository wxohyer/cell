#![cfg(feature = "pathtrace")]
use render::pathtrace::tracer::TraceImage;
use std::{cell::Cell, mem::size_of};

fn image() -> TraceImage {
    TraceImage {
        width: 2,
        height: 1,
        epoch: 7,
        pixels: vec![[0.4, 0.2, 0.1, 0.5]; 2],
        samples: vec![4; 2],
        albedo: Some(vec![[0.2; 3]; 3]),
        normals: Some(vec![[0., 0., 1.]; 1]),
        invalid_samples: 0,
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
