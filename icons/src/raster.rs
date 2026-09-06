use crate::{ColorMode, IconError, IconSource, SourceKind};
use quick_xml::{Reader, events::Event};
use resvg::{tiny_skia, usvg};
use std::{
    collections::{HashMap, HashSet},
    io::Cursor,
    str::FromStr,
};

pub(crate) enum Document {
    Svg {
        tree: usvg::Tree,
        view_box: Option<[f32; 4]>,
    },
    Png(image::RgbaImage),
}

impl Document {
    pub fn size(&self) -> (u32, u32) {
        match self {
            Self::Svg { tree, .. } => (
                tree.size().width().ceil() as u32,
                tree.size().height().ceil() as u32,
            ),
            Self::Png(i) => i.dimensions(),
        }
    }
    pub fn cost(&self, source_bytes: usize) -> usize {
        let pixels = match self {
            Self::Png(i) => Some(i.dimensions()),
            _ => None,
        };
        normalization_cost(source_bytes, pixels)
    }
    pub fn validate(&self, mode: ColorMode, expected: Option<[f32; 4]>) -> Result<(), IconError> {
        match self {
            Self::Svg { tree, view_box } => {
                if expected.is_some() && expected.as_ref() != view_box.as_ref() {
                    return Err(IconError::Invalid("root/viewBox mismatch".into()));
                }
                if mode == ColorMode::Symbolic {
                    validate_symbolic(tree.root(), &mut None)?;
                }
            }
            Self::Png(i) => {
                if expected.is_some() {
                    return Err(IconError::Invalid(
                        "PNG cannot declare an SVG viewBox".into(),
                    ));
                }
                if mode == ColorMode::Symbolic {
                    let mut color = None;
                    for p in i.pixels().filter(|p| p[3] != 0) {
                        let rgb = [p[0], p[1], p[2]];
                        if color.is_some_and(|c| c != rgb) {
                            return Err(IconError::Invalid(
                                "multicolor PNG declared symbolic mask".into(),
                            ));
                        }
                        color = Some(rgb);
                    }
                }
            }
        }
        Ok(())
    }
}

fn normalization_cost(source_bytes: usize, pixels: Option<(u32, u32)>) -> usize {
    let reserved = source_bytes.saturating_mul(32).max(1024);
    pixels.map_or(reserved, |(w, h)| {
        reserved.max(
            (w as usize)
                .saturating_mul(h as usize)
                .saturating_mul(4)
                .saturating_add(source_bytes),
        )
    })
}

pub(crate) fn parse(source: &IconSource, available: usize) -> Result<Document, IconError> {
    if source.bytes.len() > 1024 * 1024 {
        return Err(IconError::Budget("source exceeds 1 MiB".into()));
    }
    if normalization_cost(source.bytes.len(), None) > available {
        return Err(IconError::Budget("normalized sources".into()));
    }
    match source.kind {
        SourceKind::Svg => {
            let view_box = validate_svg(&source.bytes)?;
            let t = usvg::Tree::from_data(&source.bytes, &usvg::Options::default())
                .map_err(|e| IconError::Invalid(e.to_string()))?;
            if t.size().width() > 4096.0 || t.size().height() > 4096.0 {
                return Err(IconError::Budget("SVG viewport".into()));
            }
            Ok(Document::Svg { tree: t, view_box })
        }
        SourceKind::Png => {
            // PNG header inspection may also allocate for auxiliary chunks. Apply
            // backend limits to both passes, before reading or decoding pixels.
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(2048);
            limits.max_image_height = Some(2048);
            limits.max_alloc = Some(available.min(16 * 1024 * 1024) as u64);
            let reader = || {
                let mut reader = image::ImageReader::with_format(
                    Cursor::new(source.bytes.as_ref()),
                    image::ImageFormat::Png,
                );
                reader.limits(limits.clone());
                reader
            };
            let (w, h) = reader().into_dimensions().map_err(png_error)?;
            if w == 0
                || h == 0
                || w > 2048
                || h > 2048
                || u64::from(w) * u64::from(h) * 4 > 16 * 1024 * 1024
            {
                return Err(IconError::Budget("PNG decoded pixels".into()));
            }
            if normalization_cost(source.bytes.len(), Some((w, h))) > available {
                return Err(IconError::Budget("normalized PNG pixels".into()));
            }
            let i = reader().decode().map_err(png_error)?.into_rgba8();
            Ok(Document::Png(i))
        }
    }
}

fn png_error(error: image::ImageError) -> IconError {
    if matches!(error, image::ImageError::Limits(_)) {
        IconError::Budget(format!("PNG decoder: {error}"))
    } else {
        IconError::Invalid(error.to_string())
    }
}

fn validate_symbolic(
    group: &usvg::Group,
    color: &mut Option<usvg::Color>,
) -> Result<(), IconError> {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => validate_symbolic(g, color)?,
            usvg::Node::Path(p) => {
                for paint in p
                    .fill()
                    .map(|f| f.paint())
                    .into_iter()
                    .chain(p.stroke().map(|s| s.paint()))
                {
                    let usvg::Paint::Color(c) = paint else {
                        return Err(IconError::Invalid(
                            "gradient/pattern declared symbolic".into(),
                        ));
                    };
                    if color.is_some_and(|old| old != *c) {
                        return Err(IconError::Invalid(
                            "multicolor SVG declared symbolic".into(),
                        ));
                    }
                    *color = Some(*c);
                }
            }
            _ => return Err(IconError::Unsupported("non-path normalized node".into())),
        }
    }
    Ok(())
}

fn validate_svg(bytes: &[u8]) -> Result<Option<[f32; 4]>, IconError> {
    let mut reader = Reader::from_reader(bytes);
    let mut depth = 0usize;
    let mut nodes = 0usize;
    let mut commands = 0usize;
    let mut view_box = None;
    let mut root = false;
    let mut ids = HashMap::new();
    let mut paint_references = Vec::new();
    loop {
        let event = reader
            .read_event()
            .map_err(|e| IconError::Invalid(e.to_string()))?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                // Empty nodes contribute to the same complexity budget but not nesting.
                nodes += 1;
                let name = e.name();
                let tag = std::str::from_utf8(name.as_ref())
                    .map_err(|e| IconError::Invalid(e.to_string()))?;
                let is_root = depth == 0;
                if is_root {
                    if root || tag != "svg" {
                        return Err(IconError::Invalid("expected one SVG root".into()));
                    }
                    root = true;
                }
                if !matches!(
                    tag,
                    "svg"
                        | "g"
                        | "path"
                        | "circle"
                        | "ellipse"
                        | "rect"
                        | "line"
                        | "polyline"
                        | "polygon"
                        | "defs"
                        | "linearGradient"
                        | "radialGradient"
                        | "stop"
                        | "title"
                        | "desc"
                ) {
                    return Err(IconError::Unsupported(tag.into()));
                }
                for a in e.attributes() {
                    let a = a.map_err(|e| IconError::Invalid(e.to_string()))?;
                    let key = std::str::from_utf8(a.key.as_ref())
                        .map_err(|e| IconError::Invalid(e.to_string()))?;
                    let v = a
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map_err(|e| IconError::Invalid(e.to_string()))?;
                    if key.ends_with("href")
                        || key.starts_with("on")
                        || matches!(key, "filter" | "mask" | "clip-path" | "style" | "class")
                    {
                        return Err(IconError::Unsupported(format!("attribute {key}")));
                    }
                    validate_attribute(key, &v, &mut paint_references)?;
                    if key == "id" && ids.insert(v.to_string(), tag.to_owned()).is_some() {
                        return Err(IconError::Invalid(format!("duplicate SVG id: {v}")));
                    }
                    if key == "d" {
                        validate_path(&v, &mut commands)?;
                    }
                    if key == "points" {
                        let mut coordinates = 0usize;
                        for n in svgtypes::NumberListParser::from(v.as_ref()) {
                            let n = n.map_err(|e| IconError::Invalid(format!("points: {e}")))?;
                            if !(n as f32).is_finite() {
                                return Err(IconError::Invalid("points coordinate".into()));
                            }
                            coordinates += 1;
                            if coordinates % 2 == 0 {
                                commands += 1;
                            }
                            check_commands(commands)?;
                        }
                        if coordinates % 2 != 0 {
                            return Err(IconError::Invalid(
                                "points require coordinate pairs".into(),
                            ));
                        }
                    }
                    if tag == "svg" && key == "viewBox" {
                        let mut n = [0f32; 4];
                        let mut count = 0usize;
                        for value in svgtypes::NumberListParser::from(v.as_ref()) {
                            let value = value
                                .map_err(|e| IconError::Invalid(format!("viewBox: {e}")))?
                                as f32;
                            if count == 4 || !value.is_finite() {
                                return Err(IconError::Invalid("viewBox".into()));
                            }
                            n[count] = value;
                            count += 1;
                        }
                        if count != 4 || n[2] <= 0.0 || n[3] <= 0.0 {
                            return Err(IconError::Invalid("viewBox".into()));
                        }
                        if is_root {
                            view_box = Some(n);
                        }
                    }
                }
                if nodes > 4096 {
                    return Err(IconError::Budget("SVG nodes".into()));
                }
                // The limit includes empty nodes at their actual nesting level.
                if depth >= 64 {
                    return Err(IconError::Budget("SVG depth".into()));
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| IconError::Invalid("SVG nesting".into()))?;
            }
            Event::Text(text)
                if depth == 0 && text.as_ref().iter().any(|b| !b.is_ascii_whitespace()) =>
            {
                return Err(IconError::Invalid("text outside SVG root".into()));
            }
            Event::DocType(_) | Event::PI(_) => {
                return Err(IconError::Unsupported("DTD/processing instruction".into()));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !root || depth != 0 {
        return Err(IconError::Invalid("SVG root/nesting".into()));
    }
    for reference in paint_references {
        if !ids
            .get(&reference)
            .is_some_and(|tag| matches!(tag.as_str(), "linearGradient" | "radialGradient"))
        {
            return Err(IconError::Invalid(format!("missing gradient: {reference}")));
        }
    }
    Ok(view_box)
}

/// The small-icon profile is explicit: do not let usvg's recovery defaults turn
/// misspelled colors, invalid transforms or unknown drawing attributes into pixels.
fn validate_attribute(
    key: &str,
    value: &str,
    paint_references: &mut Vec<String>,
) -> Result<(), IconError> {
    let raw_value = value;
    let value = value.trim();
    let invalid = || IconError::Invalid(format!("SVG attribute {key}: {value}"));
    let finite = |number: f64| -> Result<(), IconError> {
        if (number as f32).is_finite() {
            Ok(())
        } else {
            Err(invalid())
        }
    };
    let length = || -> Result<svgtypes::Length, IconError> {
        let length = svgtypes::Length::from_str(value).map_err(|_| invalid())?;
        finite(length.number)?;
        Ok(length)
    };
    let one_of = |allowed: &[&str]| -> Result<(), IconError> {
        if allowed.contains(&value) {
            Ok(())
        } else {
            Err(invalid())
        }
    };
    // These SVG presentation properties support explicit inheritance. Geometry,
    // identifiers and resource links are deliberately not covered by this rule.
    if value == "inherit"
        && matches!(
            key,
            "fill"
                | "stroke"
                | "color"
                | "stop-color"
                | "fill-opacity"
                | "stroke-opacity"
                | "opacity"
                | "stop-opacity"
                | "fill-rule"
                | "clip-rule"
                | "stroke-width"
                | "stroke-linecap"
                | "stroke-linejoin"
                | "stroke-miterlimit"
                | "stroke-dasharray"
                | "stroke-dashoffset"
                | "visibility"
                | "display"
                | "shape-rendering"
                | "paint-order"
                | "font-size"
        )
    {
        return Ok(());
    }
    match key {
        "d" | "points" | "viewBox" => Ok(()), // Strictly checked by the geometry pass.
        "id" => {
            if value.is_empty() || raw_value.chars().any(char::is_whitespace) {
                Err(invalid())
            } else {
                Ok(())
            }
        }
        "xmlns" => one_of(&["http://www.w3.org/2000/svg"]),
        "xmlns:xlink" => one_of(&["http://www.w3.org/1999/xlink"]),
        "version" => one_of(&["1.0", "1.1", "2.0"]),
        "xml:space" => one_of(&["default", "preserve"]),
        "xml:lang" | "role" | "aria-label" | "aria-labelledby" | "aria-describedby" => Ok(()),
        key if key.starts_with("data-") => Ok(()),
        "width" | "height" | "r" | "rx" | "ry" | "fr" | "stroke-width" | "font-size" => {
            let n = length()?.number;
            if n < 0.0 { Err(invalid()) } else { Ok(()) }
        }
        "x" | "y" | "x1" | "y1" | "x2" | "y2" | "cx" | "cy" | "fx" | "fy" | "stroke-dashoffset" => {
            length().map(|_| ())
        }
        "opacity" | "fill-opacity" | "stroke-opacity" | "stop-opacity" | "offset" => {
            let n = length()?;
            if !matches!(
                n.unit,
                svgtypes::LengthUnit::None | svgtypes::LengthUnit::Percent
            ) {
                return Err(invalid());
            }
            // SVG deliberately clamps finite opacity and stop-offset values.
            Ok(())
        }
        "stroke-miterlimit" => {
            let n = svgtypes::Number::from_str(value).map_err(|_| invalid())?.0;
            finite(n)?;
            if n < 1.0 { Err(invalid()) } else { Ok(()) }
        }
        "stroke-dasharray" => {
            if value == "none" {
                return Ok(());
            }
            let mut count = 0usize;
            for length in svgtypes::LengthListParser::from(value) {
                let length = length.map_err(|_| invalid())?;
                finite(length.number)?;
                if length.number < 0.0 {
                    return Err(invalid());
                }
                count += 1;
                if count > 65536 {
                    return Err(IconError::Budget("SVG dash array".into()));
                }
            }
            if count == 0 { Err(invalid()) } else { Ok(()) }
        }
        "transform" | "gradientTransform" => {
            if value.is_empty() {
                return Err(invalid());
            }
            let t = svgtypes::Transform::from_str(value).map_err(|_| invalid())?;
            for n in [t.a, t.b, t.c, t.d, t.e, t.f] {
                finite(n)?;
            }
            Ok(())
        }
        "preserveAspectRatio" => svgtypes::AspectRatio::from_str(value)
            .map(|_| ())
            .map_err(|_| invalid()),
        "color" | "stop-color" => {
            if value == "currentColor" {
                return Ok(());
            }
            svgtypes::Color::from_str(value)
                .map(|_| ())
                .map_err(|_| invalid())
        }
        "fill" | "stroke" => {
            let paint = svgtypes::Paint::from_str(value).map_err(|_| invalid())?;
            match paint {
                svgtypes::Paint::FuncIRI(id, None) => {
                    paint_references.push(id.to_owned());
                    Ok(())
                }
                svgtypes::Paint::ContextFill | svgtypes::Paint::ContextStroke => {
                    Err(IconError::Unsupported(format!("paint {value}")))
                }
                _ => Ok(()),
            }
        }
        "fill-rule" | "clip-rule" => one_of(&["nonzero", "evenodd"]),
        "stroke-linecap" => one_of(&["butt", "round", "square"]),
        "stroke-linejoin" => one_of(&["miter", "miter-clip", "round", "bevel"]),
        "gradientUnits" => one_of(&["userSpaceOnUse", "objectBoundingBox"]),
        "spreadMethod" => one_of(&["pad", "reflect", "repeat"]),
        "visibility" => one_of(&["visible", "hidden", "collapse"]),
        "display" => one_of(&["none", "inline", "block"]),
        "overflow" => one_of(&["visible", "hidden", "scroll", "auto"]),
        "shape-rendering" => one_of(&["auto", "optimizeSpeed", "crispEdges", "geometricPrecision"]),
        "paint-order" => {
            if value == "normal" {
                return Ok(());
            }
            let mut seen = HashSet::new();
            for part in value.split_ascii_whitespace() {
                if !matches!(part, "fill" | "stroke" | "markers") || !seen.insert(part) {
                    return Err(invalid());
                }
            }
            if seen.is_empty() {
                Err(invalid())
            } else {
                Ok(())
            }
        }
        "isolation" => one_of(&["auto", "isolate"]),
        "mix-blend-mode" => one_of(&[
            "normal",
            "multiply",
            "screen",
            "overlay",
            "darken",
            "lighten",
            "color-dodge",
            "color-burn",
            "hard-light",
            "soft-light",
            "difference",
            "exclusion",
            "hue",
            "saturation",
            "color",
            "luminosity",
        ]),
        _ => Err(IconError::Unsupported(format!("attribute {key}"))),
    }
}

fn check_commands(commands: usize) -> Result<(), IconError> {
    if commands > 65536 {
        Err(IconError::Budget("SVG path commands".into()))
    } else {
        Ok(())
    }
}

fn validate_path(value: &str, commands: &mut usize) -> Result<(), IconError> {
    use svgtypes::PathSegment::*;
    for segment in svgtypes::PathParser::from(value) {
        let segment = segment.map_err(|e| IconError::Invalid(format!("path: {e}")))?;
        let finite = |values: &[f64]| values.iter().all(|v| (*v as f32).is_finite());
        let valid = match segment {
            MoveTo { x, y, .. } | LineTo { x, y, .. } | SmoothQuadratic { x, y, .. } => {
                finite(&[x, y])
            }
            HorizontalLineTo { x, .. } => finite(&[x]),
            VerticalLineTo { y, .. } => finite(&[y]),
            CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
                ..
            } => finite(&[x1, y1, x2, y2, x, y]),
            SmoothCurveTo { x2, y2, x, y, .. } => finite(&[x2, y2, x, y]),
            Quadratic { x1, y1, x, y, .. } => finite(&[x1, y1, x, y]),
            EllipticalArc {
                rx,
                ry,
                x_axis_rotation,
                x,
                y,
                ..
            } => finite(&[rx, ry, x_axis_rotation, x, y]),
            ClosePath { .. } => true,
        };
        if !valid {
            return Err(IconError::Invalid("path coordinate".into()));
        }
        *commands += 1;
        check_commands(*commands)?;
    }
    Ok(())
}

pub(crate) fn render(
    doc: &Document,
    width: u32,
    height: u32,
    mode: ColorMode,
) -> Result<Vec<u8>, IconError> {
    let mut result = vec![0; (width * height * 4) as usize];
    match doc {
        Document::Svg { tree: t, .. } => {
            let scale = (width as f32 / t.size().width()).min(height as f32 / t.size().height());
            let x = (width as f32 - t.size().width() * scale) * 0.5;
            let y = (height as f32 - t.size().height() * scale) * 0.5;
            let mut pixmap = tiny_skia::Pixmap::new(width, height)
                .ok_or_else(|| IconError::Budget("raster allocation".into()))?;
            resvg::render(
                t,
                tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, x, y),
                &mut pixmap.as_mut(),
            );
            result.copy_from_slice(pixmap.data());
            for p in result.chunks_exact_mut(4) {
                if p[3] != 0 {
                    for c in 0..3 {
                        p[c] = ((u32::from(p[c]) * 255 + u32::from(p[3]) / 2) / u32::from(p[3]))
                            .min(255) as u8;
                    }
                }
            }
        }
        Document::Png(i) => {
            let scale = (width as f32 / i.width() as f32).min(height as f32 / i.height() as f32);
            let w = (i.width() as f32 * scale).round().max(1.0) as u32;
            let h = (i.height() as f32 * scale).round().max(1.0) as u32;
            let offset = |x: u32, y: u32| {
                (((y + (height - h) / 2) * width + x + (width - w) / 2) * 4) as usize
            };
            if (w, h) == i.dimensions() {
                // No resampling means no premultiplication round trip: preserve
                // even the original straight RGB of very low-alpha source pixels.
                for y in 0..h {
                    for x in 0..w {
                        let target = offset(x, y);
                        result[target..target + 4].copy_from_slice(&i.get_pixel(x, y).0);
                    }
                }
            } else {
                // The source was checked to be at most 2048x2048 during parsing.
                // This bounded f32 scratch buffer can be larger than the retained
                // RGBA8 cache budget; quantize only after unpremultiplication.
                let premult = image::Rgba32FImage::from_fn(i.width(), i.height(), |x, y| {
                    let p = i.get_pixel(x, y);
                    let alpha = f32::from(p[3]) / 255.0;
                    image::Rgba([
                        f32::from(p[0]) / 255.0 * alpha,
                        f32::from(p[1]) / 255.0 * alpha,
                        f32::from(p[2]) / 255.0 * alpha,
                        alpha,
                    ])
                });
                let resized =
                    image::imageops::resize(&premult, w, h, image::imageops::FilterType::Triangle);
                drop(premult);
                for y in 0..h {
                    for x in 0..w {
                        let p = resized.get_pixel(x, y);
                        let target = offset(x, y);
                        let alpha = p[3].clamp(0.0, 1.0);
                        result[target + 3] = (alpha * 255.0).round() as u8;
                        if alpha > 0.0 {
                            for c in 0..3 {
                                result[target + c] =
                                    ((p[c] / alpha).clamp(0.0, 1.0) * 255.0).round() as u8;
                            }
                        }
                    }
                }
            }
        }
    }
    if mode == ColorMode::Symbolic {
        for p in result.chunks_exact_mut(4) {
            p[..3].fill(255);
        }
    } else {
        // Extend only RGB into transparent neighbors; coverage is unchanged.
        for _ in 0..2 {
            let old = result.clone();
            for y in 0..height {
                for x in 0..width {
                    let i = ((y * width + x) * 4) as usize;
                    if old[i + 3] != 0 {
                        continue;
                    }
                    for (nx, ny) in [
                        (x.saturating_sub(1), y),
                        ((x + 1).min(width - 1), y),
                        (x, y.saturating_sub(1)),
                        (x, (y + 1).min(height - 1)),
                    ] {
                        let j = ((ny * width + nx) * 4) as usize;
                        if old[j + 3] != 0 || old[j..j + 3].iter().any(|v| *v != 0) {
                            result[i..i + 3].copy_from_slice(&old[j..j + 3]);
                            break;
                        }
                    }
                }
            }
        }
    }
    Ok(result)
}
