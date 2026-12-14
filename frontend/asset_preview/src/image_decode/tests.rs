use super::*;
use image::{ImageBuffer, Rgb, Rgba};

fn encode(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, format).unwrap();
    output.into_inner()
}

#[test]
fn common_lossless_formats_decode_real_bytes_with_rgba() {
    for (format, name) in [
        (ImageFormat::Png, "alpha.png"),
        (ImageFormat::Tga, "alpha.tga"),
        (ImageFormat::WebP, "alpha.webp"),
        (ImageFormat::Tiff, "alpha.tiff"),
    ] {
        let pixels = vec![
            245, 31, 47, 255, 12, 223, 59, 128, 10, 20, 230, 64, 0, 0, 0, 0,
        ];
        let image = DynamicImage::ImageRgba8(ImageBuffer::from_raw(2, 2, pixels.clone()).unwrap());
        let bytes = encode(image, format);
        let result = decode_image_preview(&bytes, name).unwrap();
        assert_eq!(result.source_size, (2, 2), "{name}");
        assert_eq!(result.preview.pixels.as_ref(), pixels, "{name}");
        assert_eq!(result.thumbnail.pixels.len(), 16);
    }
}

#[test]
fn bmp_gif_and_jpeg_are_decoded_as_images() {
    for (format, name) in [
        (ImageFormat::Bmp, "color.bmp"),
        (ImageFormat::Gif, "color.gif"),
        (ImageFormat::Jpeg, "color.jpg"),
    ] {
        let image = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(8, 8, Rgb([220, 40, 60])));
        let bytes = encode(image, format);
        let result = decode_image_preview(&bytes, name).unwrap();
        assert_eq!(result.source_size, (8, 8));
        let pixel = &result.preview.pixels[..4];
        for (&actual, expected) in pixel[..3].iter().zip([220i16, 40, 60]) {
            assert!(
                (i16::from(actual) - expected).abs() < 5,
                "{name}: {pixel:?}"
            );
        }
        assert_eq!(pixel[3], 255);
        if format == ImageFormat::Gif {
            assert!(result.note.contains("首帧"));
        }
    }
}

#[test]
fn tga_uses_extension_hint_without_magic_signature() {
    let mut bytes = vec![0; 18];
    bytes[2] = 2;
    bytes[12] = 2;
    bytes[14] = 1;
    bytes[16] = 24;
    bytes[17] = 0x20;
    bytes.extend_from_slice(&[0, 0, 255, 0, 255, 0]);
    let result = decode_image_preview(&bytes, "UPPER.TGA").unwrap();
    assert_eq!(
        result.preview.pixels.as_ref(),
        [255, 0, 0, 255, 0, 255, 0, 255]
    );
    assert!(decode_image_preview(&bytes, "unknown.bin").is_err());
}

#[test]
fn jpeg_exif_orientation_is_applied_to_preview_geometry() {
    let source = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(2, 3, Rgb([180, 80, 30])));
    let bytes = encode(source, ImageFormat::Jpeg);
    // EXIF 小端 TIFF IFD，orientation=6，表示顺时针旋转 90 度。
    let exif = [
        b'E', b'x', b'i', b'f', 0, 0, b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 1, 3, 0, 1, 0, 0,
        0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut oriented = Vec::new();
    oriented.extend_from_slice(&bytes[..2]);
    oriented.extend_from_slice(&[0xff, 0xe1]);
    oriented.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    oriented.extend_from_slice(&exif);
    oriented.extend_from_slice(&bytes[2..]);
    let result = decode_image_preview(&oriented, "rotated.jpg").unwrap();
    assert_eq!(result.source_size, (3, 2));
    assert_eq!((result.preview.width, result.preview.height), (3, 2));
}

#[test]
fn hdr_and_exr_preserve_alpha_and_use_explicit_display_mapping() {
    let mut hdr = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut hdr)
        .encode(&[Rgb([4.0, 1.0, 0.25])], 1, 1)
        .unwrap();
    let result = decode_image_preview(&hdr, "studio.hdr").unwrap();
    assert_eq!(result.source_size, (1, 1));
    assert_eq!(result.preview.pixels.as_ref(), [231, 188, 124, 255]);
    assert!(result.note.contains("Reinhard"));
    let image =
        DynamicImage::ImageRgba32F(ImageBuffer::from_pixel(1, 1, Rgba([4.0, 1.0, 0.25, 0.5])));
    let exr = encode(image, ImageFormat::OpenExr);
    let result = decode_image_preview(&exr, "studio.exr").unwrap();
    assert_eq!(result.preview.pixels.as_ref(), [231, 188, 124, 128]);
    assert!(result.note.contains("HDR"));
}

#[test]
fn sixteen_bit_png_discloses_display_conversion() {
    let image = DynamicImage::ImageRgba16(ImageBuffer::from_pixel(
        1,
        1,
        Rgba([65535, 0, 32768, 32768]),
    ));
    let bytes = encode(image, ImageFormat::Png);
    let result = decode_image_preview(&bytes, "depth.png").unwrap();
    assert_eq!(result.preview.pixels.as_ref(), [255, 0, 128, 128]);
    assert!(result.note.contains("高位深"));
    assert!(result.color_info.contains("Rgba16"));
}

#[test]
fn large_display_projection_is_bounded_and_disclosed() {
    let width = 8192;
    let height = 2;
    let pixels: Arc<[u8]> = vec![255; width as usize * height as usize * 4].into();
    let result = preview_from_rgba(pixels, width, height, "RGBA", "RGBA8").unwrap();
    assert_eq!(result.source_size, (width, height));
    assert_eq!((result.preview.width, result.preview.height), (4096, 1));
    assert!(result.thumbnail.width <= 160 && result.thumbnail.height <= 160);
    assert!(result.note.contains("降采样"));
}

#[test]
fn landscape_and_portrait_projections_keep_one_scale_for_both_axes() {
    for (width, height, thumbnail, preview) in [
        (800, 400, (160, 80), (800, 400)),
        (400, 800, (80, 160), (400, 800)),
        (8192, 64, (160, 1), (4096, 32)),
        (64, 8192, (1, 160), (32, 4096)),
    ] {
        let pixels: Arc<[u8]> = vec![255; width as usize * height as usize * 4].into();
        let result = preview_from_rgba(pixels, width, height, "RGBA", "RGBA8").unwrap();
        assert_eq!((result.thumbnail.width, result.thumbnail.height), thumbnail);
        assert_eq!((result.preview.width, result.preview.height), preview);
        assert_eq!(result.source_size, (width, height));
    }
}

#[test]
fn malformed_headers_and_pixel_budgets_fail_before_large_allocation() {
    for bytes in [
        b"".as_slice(),
        b"not an image",
        b"\x89PNG\r\n\x1a\n",
        b"#?RADIANCE\n",
    ] {
        assert!(decode_image_preview(bytes, "broken.png").is_err());
    }
    for (width, height) in [(0, 1), (1, 0), (u32::MAX, 1), (8193, 8193), (65536, 65536)] {
        assert!(checked_rgba_len(width, height).is_err());
    }
    assert!(preview_from_rgba(Arc::from([0u8; 3]), 1, 1, "RGBA", "RGBA8").is_err());
    // 极小 TGA 头部声明 65535² 尺寸；解码器须在分配像素前拒绝。
    let mut tga = [0; 18];
    tga[2] = 2;
    tga[12..16].fill(255);
    tga[16] = 24;
    assert!(decode_image_preview(&tga, "oversize.tga").is_err());
}

#[test]
fn truncated_rasters_return_errors() {
    for (format, name) in [
        (ImageFormat::Png, "x.png"),
        (ImageFormat::Tga, "x.tga"),
        (ImageFormat::Bmp, "x.bmp"),
        (ImageFormat::WebP, "x.webp"),
        (ImageFormat::Tiff, "x.tif"),
        (ImageFormat::OpenExr, "x.exr"),
    ] {
        let source = if format == ImageFormat::OpenExr {
            DynamicImage::ImageRgba32F(ImageBuffer::from_pixel(2, 2, Rgba([1.0, 0.5, 0.25, 1.0])))
        } else {
            DynamicImage::ImageRgba8(ImageBuffer::from_pixel(2, 2, Rgba([10, 20, 30, 255])))
        };
        let bytes = encode(source, format);
        for n in [0, 1, bytes.len() / 4, bytes.len() / 2] {
            assert!(
                decode_image_preview(&bytes[..n], name).is_err(),
                "{name}/{n}"
            );
        }
    }
}

#[test]
fn svg_browser_preview_keeps_transparency_and_bounds_large_output() {
    let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4096" height="2048">
      <rect width="2048" height="2048" style="fill:red"/>
    </svg>"#;
    let thumbnail = decode_image_preview_for_interest(bytes, "Circuit.SVG", false).unwrap();
    assert!(Arc::ptr_eq(
        &thumbnail.preview.pixels,
        &thumbnail.thumbnail.pixels
    ));
    assert_eq!(thumbnail.preview.width, THUMBNAIL_EDGE);
    assert!(thumbnail.vector.is_none());
    let p = decode_image_preview(bytes, "Circuit.SVG").unwrap();
    assert_eq!(p.format, "SVG");
    assert!(p.vector.is_some());
    assert_eq!(p.source_size, (4096, 2048));
    assert_eq!((p.preview.width, p.preview.height), (2048, 1024));
    assert_eq!((p.thumbnail.width, p.thumbnail.height), (160, 80));
    for img in [p.preview, p.thumbnail] {
        assert_eq!(
            img.pixels.len(),
            img.width as usize * img.height as usize * 4
        );
        assert_eq!(&img.pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&img.pixels[img.pixels.len() - 4..], &[0, 0, 0, 0]);
    }
    assert!(decode_image_preview(b"<svg><text>unsupported</text></svg>", "bad.svg").is_err());
}
