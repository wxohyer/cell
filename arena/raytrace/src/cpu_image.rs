//! Host image output admission. Immutable image Arcs follow workers, messages,
//! renderer uploads and exports; encoding/SDK/driver internals remain separate.
use crate::{
    cpu_budget::{CpuBudget, CpuOwned, CpuReservation, host_cpu_budget},
    cpu_resources::{ARC_HEADER, add},
    tracer::TraceImage,
};
use cell_3d::render_recipe::RecipeDisplayProfile;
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
pub fn tone_mapped_profile(
    image: &TraceImage,
    exposure: f32,
    profile: RecipeDisplayProfile,
) -> Result<CpuOwned<Vec<u8>>, String> {
    tone_mapped_profile_with_budget(image, exposure, profile, host_cpu_budget())
}
pub(crate) fn tone_mapped_with_budget(
    image: &TraceImage,
    exposure: f32,
    budget: &CpuBudget,
) -> Result<CpuOwned<Vec<u8>>, String> {
    tone_mapped_profile_with_budget(image, exposure, RecipeDisplayProfile::NarkowiczFit, budget)
}
fn tone_mapped_profile_with_budget(
    image: &TraceImage,
    exposure: f32,
    profile: RecipeDisplayProfile,
    budget: &CpuBudget,
) -> Result<CpuOwned<Vec<u8>>, String> {
    let (rgba, mut phase) =
        image.tone_mapped_rgba8_profile_admitted(exposure, profile, |bytes| {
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
            diagnostics: Default::default(),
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
    #[test]
    fn profile_output_preserves_raw_channels_and_keeps_the_same_admission_charge() {
        let image = image();
        let raw = image.pixels.clone();
        let samples = image.samples.clone();
        let guides = (image.albedo.clone(), image.normals.clone());
        let bytes = size_of::<Vec<u8>>() + image.pixels.len() * 4;
        let budget = CpuBudget::new(bytes);
        let fitted = tone_mapped_profile_with_budget(
            &image,
            0.,
            RecipeDisplayProfile::NarkowiczFit,
            &budget,
        )
        .unwrap();
        let fitted_bytes = fitted.to_vec();
        assert_eq!(budget.stats().unwrap().used, bytes);
        drop(fitted);
        let linear =
            tone_mapped_profile_with_budget(&image, 0., RecipeDisplayProfile::LinearClamp, &budget)
                .unwrap();
        assert_ne!(&*linear, fitted_bytes.as_slice());
        assert_eq!(linear[3], fitted_bytes[3]);
        assert_eq!(budget.stats().unwrap().used, bytes);
        assert_eq!(image.pixels, raw);
        assert_eq!(image.samples, samples);
        assert_eq!((&image.albedo, &image.normals), (&guides.0, &guides.1));
        drop(linear);
        assert_eq!(budget.stats().unwrap().used, 0);
    }
}
