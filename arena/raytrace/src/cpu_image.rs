//! Host image output admission. Immutable image Arcs follow workers, messages,
//! renderer uploads and exports; encoding/SDK/driver internals remain separate.
use crate::{
    cpu_budget::{CpuBudget, CpuOwned, CpuReservation, host_cpu_budget},
    cpu_resources::{ARC_HEADER, add},
    tracer::TraceImage,
};
use std::{mem::size_of, sync::Arc};

pub(crate) fn freeze(
    image: TraceImage,
    phase: &mut CpuReservation,
) -> Result<Arc<TraceImage>, String> {
    let image = Arc::new(image);
    phase
        .bind_arc(&image, add(image.retained_layout_bytes()?, ARC_HEADER)?)
        .map_err(|e| e.to_string())?;
    Ok(image)
}
pub fn tone_mapped(image: &TraceImage, exposure: f32) -> Result<CpuOwned<Vec<u8>>, String> {
    tone_mapped_with_budget(image, exposure, host_cpu_budget())
}
pub(crate) fn tone_mapped_with_budget(
    image: &TraceImage,
    exposure: f32,
    budget: &CpuBudget,
) -> Result<CpuOwned<Vec<u8>>, String> {
    let (rgba, mut phase) = image.tone_mapped_rgba8_admitted(exposure, |bytes| {
        budget.reserve(bytes).map_err(|e| e.to_string())
    })?;
    let bytes = add(size_of::<Vec<u8>>(), rgba.capacity())?;
    phase.own(rgba, bytes).map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn image() -> TraceImage {
        TraceImage {
            shadow_catcher: None,
            width: 2,
            height: 1,
            epoch: 1,
            pixels: vec![[0.4, 0.2, 0.1, 0.5]; 2],
            samples: vec![4; 2],
            albedo: Some(vec![[0.2; 3]; 2]),
            normals: Some(vec![[0., 0., 1.]; 2]),
            invalid_samples: 0,
            debug_mode: 0,
            background_mode: 4,
        }
    }
    #[test]
    fn immutable_image_channels_and_exports_share_one_registered_charge() {
        let source = image();
        let bytes = source.retained_layout_bytes().unwrap() + ARC_HEADER;
        let budget = CpuBudget::new(bytes);
        let mut phase = budget.reserve(bytes).unwrap();
        let image = freeze(source, &mut phase).unwrap();
        drop(phase);
        let alias = image.clone();
        let (send, recv) = std::sync::mpsc::channel();
        send.send(image).unwrap();
        drop(alias);
        assert_eq!(budget.stats().unwrap().used, bytes);
        assert!(
            tone_mapped_with_budget(recv.try_iter().next().as_ref().unwrap(), 0., &budget).is_err()
        );
        assert_eq!(budget.stats().unwrap().used, 0);
    }
    #[test]
    fn tone_mapping_admits_before_copy_and_retains_through_encoding() {
        let image = image();
        let bytes = size_of::<Vec<u8>>() + image.pixels.len() * 4;
        let budget = CpuBudget::new(bytes);
        let rgba = tone_mapped_with_budget(&image, 0., &budget).unwrap();
        assert_eq!(&*rgba, &image.tone_mapped_rgba8(0.));
        assert_eq!(rgba[3], 128);
        assert_eq!(budget.stats().unwrap().used, bytes);
        assert!(tone_mapped_with_budget(&image, 0., &budget).is_err());
        drop(rgba);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
