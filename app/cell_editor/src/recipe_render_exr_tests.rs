//! Independent decoder and bounded streaming regressions; all output stays in memory.
use super::*;
use image::{ColorType, ImageDecoder, codecs::openexr::OpenExrDecoder};
use render::pathtrace::TraceDiagnosticSummary;
use std::{cell::Cell, io::Cursor, rc::Rc};

// Independently counted single-part header: magic/version and the nine encoded
// attributes/terminator, including four FLOAT channel descriptions and Rec.709.
const EXPECTED_HEADER_BYTES: u64 = 397;

fn fixture(width: u32, height: u32, background_mode: u32) -> TraceImage {
    let values = [
        [2.125, 17.0625, 257.125, 1.],
        [0.125, 0.375, 3.25, 0.25],
        [32., 1.25, 0.125, 0.], // alpha-zero additive RGB must not be discarded
        [0.000_003_814_697_3, 1.000_123_4, 65_537., 0.5],
        [-0., 0.18, 10., 0.75],
        [1., 2., 4., 1.],
    ];
    let count = width as usize * height as usize;
    TraceImage {
        width,
        height,
        epoch: 1,
        pixels: (0..count).map(|i| values[i % values.len()]).collect(),
        albedo: None,
        shadow_catcher: None,
        normals: None,
        samples: vec![1; count],
        invalid_samples: 0,
        diagnostics: TraceDiagnosticSummary::default(),
        debug_mode: 0,
        background_mode,
    }
}

fn decode(bytes: &[u8], width: u32, height: u32) -> Vec<[f32; 4]> {
    let decoder = OpenExrDecoder::new(Cursor::new(bytes)).unwrap();
    assert_eq!(decoder.dimensions(), (width, height));
    assert_eq!(decoder.color_type(), ColorType::Rgba32F);
    assert_eq!(
        decoder.total_bytes(),
        u64::from(width) * u64::from(height) * 16
    );
    let mut raw = vec![0; decoder.total_bytes() as usize];
    decoder.read_image(&mut raw).unwrap();
    raw.chunks_exact(16)
        .map(|pixel| {
            std::array::from_fn(|channel| {
                f32::from_ne_bytes(pixel[channel * 4..channel * 4 + 4].try_into().unwrap())
            })
        })
        .collect()
}

fn expected_pixel(pixel: [f32; 4], background: u32) -> [f32; 4] {
    let coverage = pixel[3];
    let mut result = pixel;
    result[3] = if background == 4 { coverage } else { 1. };
    let linear_background = match background {
        1 => Some(1.),
        2 => Some(0.18),
        _ => None,
    };
    if let Some(value) = linear_background {
        for channel in &mut result[..3] {
            *channel += (1. - coverage) * value;
        }
    }
    result
}

fn assert_pixel_bits(actual: [f32; 4], expected: [f32; 4]) {
    assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
}

fn attributes(bytes: &[u8]) -> (usize, std::collections::BTreeMap<String, (String, Vec<u8>)>) {
    fn string(bytes: &[u8], at: &mut usize) -> String {
        let start = *at;
        while bytes[*at] != 0 {
            *at += 1;
        }
        let value = std::str::from_utf8(&bytes[start..*at]).unwrap().to_owned();
        *at += 1;
        value
    }
    assert_eq!(
        u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
        20_000_630
    );
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
    let mut at = 8;
    let mut result = std::collections::BTreeMap::new();
    loop {
        let name = string(bytes, &mut at);
        if name.is_empty() {
            break;
        }
        let kind = string(bytes, &mut at);
        let len = i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert!(len >= 0);
        at += 4;
        let value = bytes[at..at + len as usize].to_vec();
        at += len as usize;
        assert!(result.insert(name, (kind, value)).is_none());
    }
    (at, result)
}

#[test]
fn exr_float32_cross_decode_preserves_hdr_associated_alpha_and_linear_backgrounds() {
    for background in 0..=4 {
        let image = fixture(3, 2, background);
        let mut bytes = Vec::new();
        write_trace_image(&mut bytes, &image, &|| false, |_| Ok(())).unwrap();
        let decoded = decode(&bytes, 3, 2);
        for (&actual, &source) in decoded.iter().zip(&image.pixels) {
            assert_pixel_bits(actual, expected_pixel(source, background));
        }
        assert!(
            decoded[0][2] > 255.,
            "linear HDR must not become 8-bit display data"
        );
        if background == 4 {
            assert_pixel_bits(decoded[1], [0.125, 0.375, 3.25, 0.25]);
            assert_ne!(decoded[1][0], image.pixels[1][0] / image.pixels[1][3]);
            assert_pixel_bits(decoded[2], [32., 1.25, 0.125, 0.]);
        } else {
            assert_eq!(decoded[1][3].to_bits(), 1f32.to_bits());
        }
        if background == 0 {
            // The environment's radiance is already present in raw RGB.
            assert_pixel_bits(decoded[0], image.pixels[0]);
        }
    }
}

#[test]
fn exr_exact_forecast_sha_float_channels_offsets_and_8192_metadata_boundary() {
    for (width, height) in [(1, 1), (3, 2), (31, 7), (257, 3)] {
        let image = fixture(width, height, 4);
        let forecast = estimate(width, height).unwrap();
        let independent_bytes =
            EXPECTED_HEADER_BYTES + u64::from(height) * (16 + 16 * u64::from(width));
        assert_eq!(forecast.output_bytes, independent_bytes);
        assert_eq!(forecast.row_bytes, width as usize * 16);
        let admitted = Cell::new(0);
        let mut bytes = Vec::new();
        let receipt = write_trace_image(&mut bytes, &image, &|| false, |requested| {
            admitted.set(admitted.get() + 1);
            assert_eq!(requested, forecast.scratch_bytes);
            Ok(())
        })
        .unwrap();
        assert_eq!(admitted.get(), 1);
        assert_eq!(bytes.len() as u64, independent_bytes);
        assert_eq!(receipt.bytes, independent_bytes);
        assert_eq!(receipt.scratch_capacity_bytes, forecast.row_bytes);
        assert!(forecast.scratch_bytes >= receipt.scratch_capacity_bytes);
        assert_eq!(
            receipt.sha256,
            <[u8; 32]>::from(sha2::Sha256::digest(&bytes))
        );
        let (header_len, attributes) = attributes(&bytes);
        assert_eq!(header_len as u64, EXPECTED_HEADER_BYTES);
        let (kind, channels) = &attributes["channels"];
        assert_eq!(kind, "chlist");
        assert_eq!(channels.len(), 73);
        for (index, name) in [b'A', b'B', b'G', b'R'].into_iter().enumerate() {
            let start = index * 18;
            assert_eq!(&channels[start..start + 2], &[name, 0]);
            assert_eq!(
                i32::from_le_bytes(channels[start + 2..start + 6].try_into().unwrap()),
                2
            );
            assert_eq!(&channels[start + 6..start + 10], &[0; 4]);
            assert_eq!(
                i32::from_le_bytes(channels[start + 10..start + 14].try_into().unwrap()),
                1
            );
            assert_eq!(
                i32::from_le_bytes(channels[start + 14..start + 18].try_into().unwrap()),
                1
            );
        }
        assert_eq!(channels[72], 0);
        assert_eq!(attributes["compression"], ("compression".into(), vec![0]));
        let chromaticities = &attributes["chromaticities"].1;
        let actual: Vec<_> = chromaticities
            .chunks_exact(4)
            .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
            .collect();
        assert_eq!(
            actual,
            [0.64f32, 0.33, 0.30, 0.60, 0.15, 0.06, 0.3127, 0.3290].map(f32::to_bits)
        );
        for y in 0..height as usize {
            let table = header_len + y * 8;
            let offset = u64::from_le_bytes(bytes[table..table + 8].try_into().unwrap());
            let expected = header_len + height as usize * 8 + y * (8 + width as usize * 16);
            assert_eq!(offset as usize, expected);
            assert_eq!(
                i32::from_le_bytes(bytes[expected..expected + 4].try_into().unwrap()),
                y as i32
            );
            assert_eq!(
                i32::from_le_bytes(bytes[expected + 4..expected + 8].try_into().unwrap()),
                width as i32 * 16
            );
        }
        let decoded = decode(&bytes, width, height);
        for (&actual, &expected) in decoded.iter().zip(&image.pixels) {
            assert_pixel_bits(actual, expected);
        }
    }
    // Only metadata calculation: no image or output allocation near a gigabyte.
    let boundary = estimate(8192, 8192).unwrap();
    assert_eq!(boundary.row_bytes, 131_072);
    assert_eq!(boundary.output_bytes, 397 + 8192 * (16 + 16 * 8192));
    assert!(boundary.scratch_bytes < 132 * 1024);
    for size in [(0, 1), (1, 0), (8193, 1), (1, 8193), (u32::MAX, u32::MAX)] {
        assert!(estimate(size.0, size.1).is_err());
    }
}

#[test]
fn exr_invalid_dimensions_diagnostics_pixels_coverage_and_modes_do_not_admit_or_write() {
    for mode in 0..14 {
        let mut image = fixture(1, 1, 4);
        match mode {
            0 => image.width = 0,
            1 => image.height = 8193,
            2 => image.pixels.clear(),
            3 => image.pixels.push([0.; 4]),
            4 => image.invalid_samples = 1,
            5 => image.pixels[0][0] = f32::NAN,
            6 => image.pixels[0][1] = f32::INFINITY,
            7 => image.pixels[0][2] = -0.125,
            8 => image.pixels[0][3] = -0.25,
            9 => image.pixels[0][3] = 1.25,
            10 => image.debug_mode = 1,
            11 => image.shadow_catcher = Some(vec![[0.; 3]]),
            12 => image.background_mode = 5,
            _ => image.pixels[0][3] = f32::from_bits(1f32.to_bits() + 1),
        }
        assert!(validate_image(&image).is_err(), "invalid fixture {mode}");
        let mut output = Vec::new();
        let admitted = Cell::new(false);
        assert!(
            write_trace_image(&mut output, &image, &|| false, |_| {
                admitted.set(true);
                Ok(())
            })
            .is_err()
        );
        assert!(
            !admitted.get(),
            "invalid fixture {mode} must fail before admission"
        );
        assert!(output.is_empty(), "invalid fixture {mode} must not write");
    }
}

#[test]
fn exr_initial_cancel_and_admission_refusal_write_nothing() {
    let image = fixture(2, 2, 4);
    let mut output = Vec::new();
    let admitted = Cell::new(false);
    assert!(
        write_trace_image(&mut output, &image, &|| true, |_| {
            admitted.set(true);
            Ok(())
        })
        .is_err()
    );
    assert!(!admitted.get());
    assert!(output.is_empty());
    assert!(
        write_trace_image(&mut output, &image, &|| false, |_| {
            Err::<(), String>("injected admission refusal".into())
        })
        .is_err()
    );
    assert!(output.is_empty());
}

struct Guard(Rc<Cell<usize>>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}
struct ObservedWriter {
    bytes: Vec<u8>,
    written: Rc<Cell<usize>>,
    dropped: Rc<Cell<usize>>,
    fail_after: Option<usize>,
}
impl std::io::Write for ObservedWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        assert_eq!(
            self.dropped.get(),
            0,
            "admission guard must survive every write"
        );
        let remaining = self
            .fail_after
            .map(|limit| limit.saturating_sub(self.bytes.len()));
        if remaining == Some(0) {
            return Err(std::io::Error::other("injected EXR IO failure"));
        }
        let count = bytes.len().min(7).min(remaining.unwrap_or(usize::MAX));
        self.bytes.extend_from_slice(&bytes[..count]);
        self.written.set(self.bytes.len());
        Ok(count)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn exr_partial_io_failure_and_midstream_cancel_return_no_success_and_release_guard() {
    let image = fixture(2, 3, 4);
    for io_failure in [true, false] {
        let dropped = Rc::new(Cell::new(0));
        let written = Rc::new(Cell::new(0));
        let first_complete_row = EXPECTED_HEADER_BYTES as usize + 3 * 8 + 8 + 2 * 16;
        let mut writer = ObservedWriter {
            bytes: vec![],
            written: written.clone(),
            dropped: dropped.clone(),
            fail_after: io_failure.then_some(first_complete_row + 5),
        };
        let receipt = write_trace_image(
            &mut writer,
            &image,
            &|| !io_failure && written.get() >= first_complete_row,
            |_| Ok(Guard(dropped.clone())),
        );
        assert!(receipt.is_err());
        assert!(writer.bytes.len() >= first_complete_row);
        assert!(writer.bytes.len() < estimate(2, 3).unwrap().output_bytes as usize);
        assert_eq!(dropped.get(), 1);
        assert!(
            image::load_from_memory_with_format(&writer.bytes, image::ImageFormat::OpenExr)
                .is_err()
        );
    }
}
