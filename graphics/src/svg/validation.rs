use super::{SvgError, style::InlineStyle, usvg};
use quick_xml::{Reader, Writer, XmlVersion, events::Event};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    str::FromStr,
};

pub(super) fn validate_symbolic(group: &usvg::Group) -> Result<(), SvgError> {
    validate_symbolic_group(group, &mut None)
}

fn validate_symbolic_group(
    group: &usvg::Group,
    color: &mut Option<usvg::Color>,
) -> Result<(), SvgError> {
    for node in group.children() {
        match node {
            usvg::Node::Group(g) => validate_symbolic_group(g, color)?,
            usvg::Node::Path(p) => {
                for paint in p
                    .fill()
                    .map(|f| f.paint())
                    .into_iter()
                    .chain(p.stroke().map(|s| s.paint()))
                {
                    let usvg::Paint::Color(c) = paint else {
                        return Err(SvgError::Invalid(
                            "gradient/pattern declared symbolic".into(),
                        ));
                    };
                    if color.is_some_and(|old| old != *c) {
                        return Err(SvgError::Invalid("multicolor SVG declared symbolic".into()));
                    }
                    *color = Some(*c);
                }
            }
            _ => return Err(SvgError::Unsupported("non-path normalized node".into())),
        }
    }
    Ok(())
}

pub(super) type NormalizedSvg<'a> = (Cow<'a, [u8]>, Option<[f32; 4]>);

pub(super) fn normalize_svg(bytes: &[u8]) -> Result<NormalizedSvg<'_>, SvgError> {
    let mut reader = Reader::from_reader(bytes);
    let mut depth = 0usize;
    let mut nodes = 0usize;
    let mut commands = 0usize;
    let mut view_box = None;
    let mut root = false;
    let mut ids = HashMap::new();
    let mut paint_references = Vec::new();
    // Borrow the original document unless there is an actual inline style.
    let inspect_style = bytes.windows(5).any(|part| part == b"style");
    let mut rewritten = None::<Writer<Vec<u8>>>;
    let mut copied_until = 0;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader
            .read_event()
            .map_err(|e| SvgError::Invalid(e.to_string()))?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                // Empty nodes contribute to the same complexity budget but not nesting.
                nodes += 1;
                let name = e.name();
                let tag = std::str::from_utf8(name.as_ref())
                    .map_err(|e| SvgError::Invalid(e.to_string()))?;
                let is_root = depth == 0;
                if is_root {
                    if root || tag != "svg" {
                        return Err(SvgError::Invalid("expected one SVG root".into()));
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
                    return Err(SvgError::Unsupported(tag.into()));
                }
                let style = if inspect_style {
                    e.try_get_attribute("style")
                        .map_err(|e| SvgError::Invalid(e.to_string()))?
                        .map(|a| a.normalized_value(XmlVersion::Implicit1_0))
                        .transpose()
                        .map_err(|e| SvgError::Invalid(e.to_string()))?
                } else {
                    None
                };
                let style = style.as_deref().map(InlineStyle::parse).transpose()?;
                let mut replacement = style.as_ref().map(|_| {
                    let mut tag = e.clone().into_owned();
                    tag.clear_attributes();
                    tag
                });
                for a in e.attributes() {
                    let a = a.map_err(|e| SvgError::Invalid(e.to_string()))?;
                    let key = std::str::from_utf8(a.key.as_ref())
                        .map_err(|e| SvgError::Invalid(e.to_string()))?;
                    if key == "style" || style.as_ref().is_some_and(|s| s.overrides(key)) {
                        continue;
                    }
                    let v = a
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_err(|e| SvgError::Invalid(e.to_string()))?;
                    if key.ends_with("href")
                        || key.starts_with("on")
                        || matches!(key, "filter" | "mask" | "clip-path" | "class")
                    {
                        return Err(SvgError::Unsupported(format!("attribute {key}")));
                    }
                    if key == "fr"
                        && !v
                            .parse::<svgtypes::Length>()
                            .is_ok_and(|length| length.number == 0.)
                    {
                        return Err(SvgError::Unsupported("nonzero radial start radius".into()));
                    }
                    if key == "color-interpolation" && v != "sRGB" && v != "auto" {
                        return Err(SvgError::Unsupported(
                            "color-interpolation requires sRGB".into(),
                        ));
                    }
                    validate_attribute(key, &v, &mut paint_references)?;
                    if key == "id" && ids.insert(v.to_string(), tag.to_owned()).is_some() {
                        return Err(SvgError::Invalid(format!("duplicate SVG id: {v}")));
                    }
                    if let Some(tag) = &mut replacement {
                        // Preserve original attributes, including namespaces.
                        // BytesStart serializes attributes using double quotes; write the
                        // decoded value through the escaping attribute conversion.
                        tag.push_attribute((key, v.as_ref()));
                    }
                    if key == "d" {
                        validate_path(&v, &mut commands)?;
                    }
                    if key == "points" {
                        let mut coordinates = 0usize;
                        for n in svgtypes::NumberListParser::from(v.as_ref()) {
                            let n = n.map_err(|e| SvgError::Invalid(format!("points: {e}")))?;
                            if !(n as f32).is_finite() {
                                return Err(SvgError::Invalid("points coordinate".into()));
                            }
                            coordinates += 1;
                            if coordinates.is_multiple_of(2) {
                                commands += 1;
                            }
                            check_commands(commands)?;
                        }
                        if !coordinates.is_multiple_of(2) {
                            return Err(SvgError::Invalid(
                                "points require coordinate pairs".into(),
                            ));
                        }
                    }
                    if tag == "svg" && key == "viewBox" {
                        let mut n = [0f32; 4];
                        let mut count = 0usize;
                        for value in svgtypes::NumberListParser::from(v.as_ref()) {
                            let value = value
                                .map_err(|e| SvgError::Invalid(format!("viewBox: {e}")))?
                                as f32;
                            if count == 4 || !value.is_finite() {
                                return Err(SvgError::Invalid("viewBox".into()));
                            }
                            n[count] = value;
                            count += 1;
                        }
                        if count != 4 || n[2] <= 0.0 || n[3] <= 0.0 {
                            return Err(SvgError::Invalid("viewBox".into()));
                        }
                        if is_root {
                            view_box = Some(n);
                        }
                    }
                }
                if let (Some(mut tag), Some(style)) = (replacement, style) {
                    for (key, value) in style.properties() {
                        validate_attribute(key, value, &mut paint_references)?;
                        tag.push_attribute((key, value));
                    }
                    let writer = rewritten
                        .get_or_insert_with(|| Writer::new(Vec::with_capacity(bytes.len())));
                    writer
                        .get_mut()
                        .extend_from_slice(&bytes[copied_until..start]);
                    writer
                        .write_event(if matches!(event, Event::Start(_)) {
                            Event::Start(tag)
                        } else {
                            Event::Empty(tag)
                        })
                        .map_err(|error| SvgError::Invalid(error.to_string()))?;
                    copied_until = reader.buffer_position() as usize;
                }
                if nodes > 4096 {
                    return Err(SvgError::Budget("SVG nodes".into()));
                }
                // The limit includes empty nodes at their actual nesting level.
                if depth >= 64 {
                    return Err(SvgError::Budget("SVG depth".into()));
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| SvgError::Invalid("SVG nesting".into()))?;
            }
            Event::Text(text)
                if depth == 0 && text.as_ref().iter().any(|b| !b.is_ascii_whitespace()) =>
            {
                return Err(SvgError::Invalid("text outside SVG root".into()));
            }
            Event::DocType(_) | Event::PI(_) => {
                return Err(SvgError::Unsupported("DTD/processing instruction".into()));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !root || depth != 0 {
        return Err(SvgError::Invalid("SVG root/nesting".into()));
    }
    for reference in paint_references {
        if !ids
            .get(&reference)
            .is_some_and(|tag| matches!(tag.as_str(), "linearGradient" | "radialGradient"))
        {
            return Err(SvgError::Invalid(format!("missing gradient: {reference}")));
        }
    }
    let source = if let Some(writer) = rewritten {
        let mut source = writer.into_inner();
        source.extend_from_slice(&bytes[copied_until..]);
        Cow::Owned(source)
    } else {
        Cow::Borrowed(bytes)
    };
    Ok((source, view_box))
}

/// The small-icon profile is explicit: do not let usvg's recovery defaults turn
/// misspelled colors, invalid transforms or unknown drawing attributes into pixels.
fn validate_attribute(
    key: &str,
    value: &str,
    paint_references: &mut Vec<String>,
) -> Result<(), SvgError> {
    let raw_value = value;
    let value = value.trim();
    let invalid = || SvgError::Invalid(format!("SVG attribute {key}: {value}"));
    let finite = |number: f64| -> Result<(), SvgError> {
        if (number as f32).is_finite() {
            Ok(())
        } else {
            Err(invalid())
        }
    };
    let length = || -> Result<svgtypes::Length, SvgError> {
        let length = svgtypes::Length::from_str(value).map_err(|_| invalid())?;
        finite(length.number)?;
        Ok(length)
    };
    let one_of = |allowed: &[&str]| -> Result<(), SvgError> {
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
                    return Err(SvgError::Budget("SVG dash array".into()));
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
                    Err(SvgError::Unsupported(format!("paint {value}")))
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
        _ => Err(SvgError::Unsupported(format!("attribute {key}"))),
    }
}

fn check_commands(commands: usize) -> Result<(), SvgError> {
    if commands > 65536 {
        Err(SvgError::Budget("SVG path commands".into()))
    } else {
        Ok(())
    }
}

fn validate_path(value: &str, commands: &mut usize) -> Result<(), SvgError> {
    use svgtypes::PathSegment::*;
    for segment in svgtypes::PathParser::from(value) {
        let segment = segment.map_err(|e| SvgError::Invalid(format!("path: {e}")))?;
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
            return Err(SvgError::Invalid("path coordinate".into()));
        }
        *commands += 1;
        check_commands(*commands)?;
    }
    Ok(())
}
