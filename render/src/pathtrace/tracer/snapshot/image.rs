//! Pixel96 chunks become one private CPU image; publication belongs to the caller.
use super::super::{
    ACCUMULATION_PIXEL_BYTES, Pixel, TraceDiagnosticSummary, TraceImage,
    accumulate_diagnostics, validate_catcher_mean, validate_guide_mean,
};

pub(super) struct ImageBuilder {
    image: TraceImage,
    expected: usize,
}

fn allocate<T>(count: usize) -> Result<Vec<T>, String> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| "CPU readback allocation failed")?;
    Ok(values)
}

impl ImageBuilder {
    /// 调用者先准入整幅 CPU 图像额度；分块解码期间不再增长数组容量。
    pub(super) fn new(
        width: u32,
        height: u32,
        epoch: u32,
        debug_mode: u32,
        background_mode: u32,
        shadow_catcher: bool,
    ) -> Result<Self, String> {
        let layout = TraceImage::readback_layout_bytes_with_catcher(
            width,
            height,
            debug_mode,
            shadow_catcher,
        )?;
        let expected = width as usize * height as usize;
        let beauty = debug_mode == 0;
        let builder = Self {
            image: TraceImage {
                width,
                height,
                epoch,
                pixels: allocate(expected)?,
                albedo: beauty.then(|| allocate(expected)).transpose()?,
                shadow_catcher: (beauty && shadow_catcher)
                    .then(|| allocate(expected))
                    .transpose()?,
                normals: beauty.then(|| allocate(expected)).transpose()?,
                samples: allocate(expected)?,
                invalid_samples: 0,
                diagnostics: TraceDiagnosticSummary::default(),
                debug_mode,
                background_mode,
            },
            expected,
        };
        if builder.image.retained_layout_bytes()? > layout {
            return Err("CPU readback capacity exceeds admitted layout".into());
        }
        Ok(builder)
    }

    /// Chunks contain whole records in image order. Discard this builder on error.
    pub(super) fn append(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (records, remainder) = bytes.as_chunks::<ACCUMULATION_PIXEL_BYTES>();
        if !remainder.is_empty() {
            return Err("CPU readback chunk byte count mismatch".into());
        }
        if self
            .image
            .pixels
            .len()
            .checked_add(records.len())
            .is_none_or(|count| count > self.expected)
        {
            return Err("CPU readback exceeds image pixel count".into());
        }
        for bytes in records {
            let p = bytemuck::pod_read_unaligned::<Pixel>(bytes);
            if p.compensation.iter().any(|v| !v.is_finite()) {
                return Err("CPU readback contains nonfinite compensation".into());
            }
            let count = if p.count[1] == self.image.epoch {
                p.count[0]
            } else {
                0
            };
            let scale = if count > 0 { 1.0 / count as f32 } else { 0.0 };
            let mean = p.sum.map(|v| v * scale);
            let catcher = if self.image.shadow_catcher.is_some() {
                let value = [p.catcher[0], p.catcher[1], p.catcher[2]].map(|v| v * scale);
                validate_catcher_mean(value, mean[3])?;
                Some(value)
            } else {
                None
            };
            let guides = if self.image.debug_mode == 0 {
                let albedo = [p.albedo[0], p.albedo[1], p.albedo[2]].map(|v| v * scale);
                let normal = [p.normal[0], p.normal[1], p.normal[2]].map(|v| v * scale);
                let coverage = p.albedo[3] * scale;
                validate_guide_mean(albedo, normal, coverage)?;
                if self.image.background_mode != 0 && (coverage - mean[3]).abs() > 1e-6 {
                    return Err("primary guide coverage differs from beauty".into());
                }
                Some((albedo, normal))
            } else {
                None
            };
            accumulate_diagnostics(
                self.image.epoch,
                p.count,
                &mut self.image.invalid_samples,
                &mut self.image.diagnostics,
            )?;
            // 本像素验证通过后同步追加，半成品始终留在 builder 内。
            self.image.pixels.push(mean);
            self.image.samples.push(count);
            if let Some(value) = catcher {
                self.image.shadow_catcher.as_mut().unwrap().push(value);
            }
            if let Some((albedo, normal)) = guides {
                self.image.albedo.as_mut().unwrap().push(albedo);
                self.image.normals.as_mut().unwrap().push(normal);
            }
        }
        Ok(())
    }

    pub(super) fn finish(self) -> Result<TraceImage, String> {
        if self.image.pixels.len() != self.expected {
            return Err("CPU readback image is incomplete".into());
        }
        Ok(self.image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel() -> Pixel {
        Pixel {
            sum: [4., 2., 1., 1.],
            count: [2, 7, 0, 0],
            catcher: [4., 1., 1., 0.],
            albedo: [1., 0.5, 0.25, 1.],
            normal: [0., 0., 1., 0.],
            compensation: [0.25, -0.25, 0.125, 0.],
        }
    }

    #[test]
    fn chunked_decode_keeps_order_guides_counts_catcher_and_diagnostics() {
        assert_eq!(std::mem::size_of::<Pixel>(), 96);
        let source = [
            pixel(),
            Pixel {
                sum: [12., 8., 4., 1.],
                count: [4, 7, 255, TraceDiagnosticSummary::BSDF],
                catcher: [8., 2., 2., 0.],
                normal: [0.5, -0.5, 0., 0.],
                ..pixel()
            },
            Pixel {
                count: [999, 6, 999, u32::MAX],
                ..pixel()
            },
            Pixel {
                sum: [0.25, 0.5, 1., 0.75],
                count: [1, 7, 1, 512],
                catcher: [2., 1., 0.25, 0.],
                albedo: [0.25, 0.5, 0.75, 0.75],
                normal: [-0.5, 0.5, 0., 0.],
                ..pixel()
            },
        ];
        // Exercise unaligned mapped-byte slices as well as irregular chunk sizes.
        let mut storage = vec![0u8];
        storage.extend_from_slice(bytemuck::cast_slice(&source));
        let bytes = &storage[1..];
        let admitted = TraceImage::readback_layout_bytes_with_catcher(2, 2, 0, true).unwrap();
        let mut builder = ImageBuilder::new(2, 2, 7, 0, 4, true).unwrap();
        assert!(builder.image.retained_layout_bytes().unwrap() <= admitted);
        for (start, end) in [(0, 1), (1, 3), (3, 4)] {
            builder.append(&bytes[start * 96..end * 96]).unwrap();
        }
        let image = builder.finish().unwrap();
        assert_eq!((image.width, image.height, image.epoch), (2, 2, 7));
        assert_eq!((image.debug_mode, image.background_mode), (0, 4));
        assert_eq!(
            image.pixels,
            [
                [2., 1., 0.5, 0.5],
                [3., 2., 1., 0.25],
                [0.; 4],
                [0.25, 0.5, 1., 0.75],
            ]
        );
        assert_eq!(image.samples, [2, 4, 0, 1]);
        assert_eq!(
            image.albedo.as_ref().unwrap(),
            &[
                [0.5, 0.25, 0.125],
                [0.25, 0.125, 0.0625],
                [0.; 3],
                [0.25, 0.5, 0.75],
            ]
        );
        assert_eq!(
            image.normals.as_ref().unwrap(),
            &[
                [0., 0., 0.5],
                [0.125, -0.125, 0.],
                [0.; 3],
                [-0.5, 0.5, 0.],
            ]
        );
        assert_eq!(
            image.shadow_catcher.as_ref().unwrap(),
            &[[2., 0.5, 0.5], [2., 0.5, 0.5], [0.; 3], [2., 1., 0.25]]
        );
        assert_eq!(image.invalid_samples, 256);
        assert_eq!(image.diagnostics.known_bits(), TraceDiagnosticSummary::BSDF);
        assert_eq!(image.diagnostics.unknown_bits(), 512);
        assert!(image.validate_diagnostics().is_err());
        assert!(image.retained_layout_bytes().unwrap() <= admitted);
    }

    #[test]
    fn incomplete_extra_and_partial_records_are_rejected_before_publication() {
        let source = [pixel(); 2];
        let bytes = bytemuck::cast_slice(&source);
        let mut missing = ImageBuilder::new(2, 1, 7, 0, 4, true).unwrap();
        missing.append(&bytes[..96]).unwrap();
        assert!(missing.finish().is_err());
        for length in [95, 97, 192] {
            let mut extra = ImageBuilder::new(1, 1, 7, 0, 4, true).unwrap();
            assert!(extra.append(&bytes[..length]).is_err());
            assert!(extra.image.pixels.is_empty());
            assert!(extra.image.samples.is_empty());
            assert!(extra.finish().is_err());
        }
        let mut extra = ImageBuilder::new(1, 1, 7, 0, 4, true).unwrap();
        extra.append(&bytes[..96]).unwrap();
        assert!(extra.append(&bytes[96..]).is_err());
        assert_eq!(extra.image.pixels.len(), 1);
        // The caller discards a builder after any append failure.
        drop(extra);
        assert!(ImageBuilder::new(0, 1, 7, 0, 0, false).is_err());
        assert!(ImageBuilder::new(4097, 4096, 7, 0, 0, false).is_err());
        assert!(ImageBuilder::new(u32::MAX, u32::MAX, 7, 0, 0, false).is_err());
    }

    #[test]
    fn compensation_guides_coverage_catcher_and_counter_faults_are_preserved() {
        let cases: [(fn(&mut Pixel), &str); 6] = [
            (
                |p| p.compensation[0] = f32::INFINITY,
                "nonfinite compensation",
            ),
            (|p| p.albedo[0] = 3., "invalid primary guide mean"),
            (|p| p.normal[1] = f32::NAN, "invalid primary guide mean"),
            (|p| p.albedo[3] = 1.5, "primary guide coverage differs"),
            (|p| p.catcher[1] = 8., "invalid shadow receiver"),
            (|p| p.count[2] = 256, "invalid shader sample counter layout"),
        ];
        for (mutate, message) in cases {
            let mut invalid = pixel();
            mutate(&mut invalid);
            let mut builder = ImageBuilder::new(1, 1, 7, 0, 4, true).unwrap();
            let error = builder.append(bytemuck::bytes_of(&invalid)).unwrap_err();
            assert!(error.contains(message), "{error}");
            assert!(builder.finish().is_err());
        }
        let mut stale = pixel();
        stale.count[1] = 6;
        stale.compensation[3] = f32::NAN;
        let mut builder = ImageBuilder::new(1, 1, 7, 0, 4, true).unwrap();
        assert!(builder.append(bytemuck::bytes_of(&stale)).is_err());
    }

    #[test]
    fn debug_views_allocate_no_guides_or_catcher_and_ignore_their_payloads() {
        let source = Pixel {
            albedo: [f32::NAN; 4],
            normal: [f32::NAN; 4],
            catcher: [f32::NAN; 4],
            ..pixel()
        };
        for debug in [1, 2] {
            let admitted =
                TraceImage::readback_layout_bytes_with_catcher(1, 1, debug, true).unwrap();
            let mut builder = ImageBuilder::new(1, 1, 7, debug, 4, true).unwrap();
            builder.append(bytemuck::bytes_of(&source)).unwrap();
            let image = builder.finish().unwrap();
            assert_eq!(image.pixels, [[2., 1., 0.5, 0.5]]);
            assert_eq!(image.samples, [2]);
            assert!(image.albedo.is_none());
            assert!(image.normals.is_none());
            assert!(image.shadow_catcher.is_none());
            assert!(image.retained_layout_bytes().unwrap() <= admitted);
        }
    }
}
