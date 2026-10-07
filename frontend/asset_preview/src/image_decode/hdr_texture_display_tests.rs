use super::*;
use cell_3d::asset::TexturePixels;
use std::cell::Cell;

fn bytes(pixels: &[[u16; 4]]) -> Vec<u8> {
    pixels
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}
fn residency(data: &[u8]) -> HdrPreviewResidency {
    HdrPreviewResidency {
        source_blocks_bytes: data.len() as u64,
        decoded_capacity_bytes: data.len() as u64,
    }
}
fn preview(data: &[u8], width: u32, height: u32, ev: f32) -> Result<ImagePreview, String> {
    preview_from_rgba16f(
        data,
        width,
        height,
        HdrDisplayParams {
            exposure_ev: ev,
            ..Default::default()
        },
        residency(data),
        MAX_DECODED_BYTES,
        None,
        &|| false,
    )
}
fn channel64(value: f64) -> u8 {
    let value = value.max(0.);
    let linear = value / (1. + value);
    let srgb = if linear <= 0.0031308 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1. / 2.4) - 0.055
    };
    (srgb.clamp(0., 1.) * 255.).round() as u8
}
#[test]
fn canonical_half_display_is_explicit_finite_reinhard_and_keeps_raw() {
    let raw = bytes(&[
        [0x4000, 0x3c00, 0xbc00, 0x3800],
        [0x8000, 0x0001, 0x7bff, 0x4000],
    ]);
    let original = raw.clone();
    let result = preview(&raw, 2, 1, 0.).unwrap();
    assert_eq!(
        result.preview.pixels.as_ref(),
        [
            channel64(2.),
            channel64(1.),
            0,
            128,
            0,
            channel64(2f64.powi(-24)),
            channel64(65504.),
            255
        ]
    );
    assert_eq!(result.preview.pixels, result.thumbnail.pixels);
    assert!(
        result.note.contains(HDR_DISPLAY_PROFILE)
            && result.note.contains("负RGB仅显示")
            && result.note.contains("alpha线性夹")
    );
    assert_eq!(raw, original);
    assert_eq!(half(0x8000).to_bits(), (-0f32).to_bits());
    assert_eq!(half(1), 2f32.powi(-24));
    assert_eq!(half(0x7bff), 65504.);
}
#[test]
fn exposure_changes_only_display_and_alpha_stays_linear() {
    let raw = bytes(&[
        [0x3c00, 0x4000, 0x3800, 0x3800],
        [0x0400, 0x3000, 0x7bff, 0xbc00],
    ]);
    let original = raw.clone();
    let zero = preview(&raw, 2, 1, 0.).unwrap();
    let plus = preview(&raw, 2, 1, 1.).unwrap();
    assert_eq!(plus.preview.pixels[0], channel64(2.));
    assert_eq!(plus.preview.pixels[1], channel64(4.));
    assert_ne!(zero.preview.pixels, plus.preview.pixels);
    assert_eq!(zero.preview.pixels[3], plus.preview.pixels[3]);
    assert_eq!(plus.preview.pixels[7], 0);
    for ev in [-24., 24.] {
        assert!(preview(&raw, 2, 1, ev).is_ok());
    }
    for ev in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -24.01, 24.01] {
        assert!(preview(&raw, 2, 1, ev).is_err());
    }
    assert_eq!(raw, original);
    assert!(HdrDisplayProfile::from_key("unknown").is_err());
}
#[test]
fn zero_ev_uses_existing_finite_channel_bytes_but_never_its_nonfinite_fallback() {
    let values = [
        0u16, 0x8000, 1, 0x03ff, 0x0400, 0x3000, 0x3800, 0x3c00, 0x4000, 0x7bff, 0xbc00,
    ];
    for v in values {
        let result = preview(&bytes(&[[v, v, v, 0x3c00]]), 1, 1, 0.).unwrap();
        assert_eq!(result.preview.pixels[0], display_hdr_channel(half(v)));
    }
    for v in [0x7c00, 0xfc00, 0x7c01, 0x7e00, 0xfc01, 0xfe00] {
        for channel in 0..4 {
            let mut pixel = [0x3c00; 4];
            pixel[channel] = v;
            let err = preview(&bytes(&[pixel]), 1, 1, 0.).unwrap_err();
            assert!(err.contains("NaN或Infinity"));
        }
    }
}
#[test]
fn checked_residency_and_admission_reject_before_pixel_scan_or_allocation() {
    let raw = bytes(&[[0x7e00, 0, 0, 0]]);
    let r = residency(&raw);
    let params = HdrDisplayParams::default();
    let layout = estimate_rgba16f_preview(1, 1, r, params).unwrap();
    assert!(layout.total_peak_bytes <= MAX_DECODED_BYTES);
    let err = preview_from_rgba16f(
        &raw,
        1,
        1,
        params,
        r,
        layout.total_peak_bytes - 1,
        None,
        &|| false,
    )
    .unwrap_err();
    assert!(
        err.contains("Host已准入峰值"),
        "budget must precede nonfinite scan: {err}"
    );
    for shape in [(0, 1), (1, 0), (u32::MAX, 1), (65536, 65536)] {
        assert!(estimate_rgba16f_preview(shape.0, shape.1, r, params).is_err());
    }
    assert!(
        estimate_rgba16f_preview(
            1,
            1,
            HdrPreviewResidency {
                source_blocks_bytes: 0,
                decoded_capacity_bytes: 8
            },
            params
        )
        .is_err()
    );
    assert!(
        estimate_rgba16f_preview(
            1,
            1,
            HdrPreviewResidency {
                source_blocks_bytes: 8,
                decoded_capacity_bytes: 7
            },
            params
        )
        .is_err()
    );
    assert!(
        estimate_rgba16f_preview(
            1,
            1,
            HdrPreviewResidency {
                source_blocks_bytes: u64::MAX,
                decoded_capacity_bytes: 8
            },
            params
        )
        .is_err()
    );
    assert!(
        estimate_rgba16f_preview(
            4096,
            4096,
            HdrPreviewResidency {
                source_blocks_bytes: 4096 * 4096 * 8,
                decoded_capacity_bytes: 4096 * 4096 * 8
            },
            params
        )
        .is_err(),
        "combined resident+display peak tightens original256MiB"
    );
    assert!(preview(&raw[..7], 1, 1, 0.).is_err());
}
#[test]
fn cancellation_during_validation_or_display_fill_returns_no_projection() {
    let raw = bytes(&vec![[0x4000, 0x3800, 0, 0x3c00]; 2048]);
    for stop_at in [1, 3, 6] {
        let calls = Cell::new(0);
        let cancelled = || {
            let n = calls.get() + 1;
            calls.set(n);
            n >= stop_at
        };
        let result = preview_from_rgba16f(
            &raw,
            2048,
            1,
            Default::default(),
            residency(&raw),
            MAX_DECODED_BYTES,
            None,
            &cancelled,
        );
        assert!(matches!(result,Err(ref e) if e.contains("已取消")));
        assert!(calls.get() >= stop_at);
    }
}
#[test]
fn typed_rgba8_factory_preserves_existing_preview_bytes_and_refuses_hdr_ev() {
    let raw = vec![128, 32, 200, 128, 0, 0, 0, 0];
    let mip = DecodedTextureMip::new_rgba8(2, 1, raw.clone());
    let r = HdrPreviewResidency {
        source_blocks_bytes: 8,
        decoded_capacity_bytes: mip.capacity_bytes(),
    };
    let result = preview_from_texture_mip(
        &mip,
        Default::default(),
        r,
        MAX_DECODED_BYTES,
        None,
        &|| false,
    )
    .unwrap();
    let old = preview_from_owned_rgba(raw.clone(), 2, 1, "Cell Texture", "RGBA8").unwrap();
    assert_eq!(result.preview.pixels, old.preview.pixels);
    assert_eq!(result.thumbnail.pixels, old.thumbnail.pixels);
    assert_eq!(mip.bytes(), raw);
    assert!(
        preview_from_texture_mip(
            &mip,
            HdrDisplayParams {
                exposure_ev: 1.,
                ..Default::default()
            },
            r,
            MAX_DECODED_BYTES,
            None,
            &|| false
        )
        .is_err()
    );
    let hdr = DecodedTextureMip {
        width: 1,
        height: 1,
        pixels: TexturePixels::Rgba16Float(bytes(&[[0x4000, 0x4000, 0x4000, 0x3c00]])),
    };
    assert!(
        preview_from_texture_mip(
            &hdr,
            Default::default(),
            residency(hdr.bytes()),
            MAX_DECODED_BYTES,
            None,
            &|| false
        )
        .is_ok()
    );
}
#[test]
fn display_and_thumbnail_fit_one_scale_and_estimator_matches_dimensions() {
    for shape in [(5000, 1), (1, 5000), (320, 80)] {
        let raw = bytes(&vec![
            [0x4000, 0x3800, 0, 0x3c00];
            (shape.0 * shape.1) as usize
        ]);
        let layout =
            estimate_rgba16f_preview(shape.0, shape.1, residency(&raw), Default::default())
                .unwrap();
        let result = preview(&raw, shape.0, shape.1, 0.).unwrap();
        assert_eq!(
            (result.preview.width, result.preview.height),
            layout.preview_size
        );
        assert_eq!(
            (result.thumbnail.width, result.thumbnail.height),
            layout.thumbnail_size
        );
        assert!(result.preview.width.max(result.preview.height) <= PREVIEW_EDGE);
        assert!(result.thumbnail.width.max(result.thumbnail.height) <= THUMBNAIL_EDGE);
    }
}
