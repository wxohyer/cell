use super::*;
fn doc(s: &str) -> SvgDocument {
    SvgDocument::parse(s.as_bytes(), 16 * 1024 * 1024).unwrap()
}
fn mesh(s: &str) -> VectorGeometry {
    doc(s).tessellate(0.1, false).unwrap()
}
fn area(g: &VectorGeometry) -> f32 {
    g.indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let a = g.vertices[t[0] as usize].position;
            let b = g.vertices[t[1] as usize].position;
            let c = g.vertices[t[2] as usize].position;
            ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5
        })
        .sum()
}
#[test]
fn holes_and_open_fill_follow_svg_rules() {
    for rule in ["evenodd", "nonzero"] {
        let s = format!(
            r#"<svg viewBox="0 0 100 100"><path fill="red" fill-rule="{rule}" d="M0 0H100V100H0Z M25 25V75H75V25Z"/></svg>"#
        );
        assert!((area(&mesh(&s)) - 7500.).abs() < 0.01);
    }
    assert!(
        (area(&mesh(
            r#"<svg viewBox="0 0 100 100"><path d="M0 0L100 0L100 100"/></svg>"#
        )) - 5000.)
            .abs()
            < 0.01
    );
    assert!(
        (area(&mesh(
            r#"<svg viewBox="0 0 100 100"><path d="M0 0L100 100L0 100L100 0Z"/></svg>"#
        )) - 5000.)
            .abs()
            < 0.01
    );
}
#[test]
fn shapes_and_transforms_are_not_silently_dropped() {
    let g = mesh(
        r#"<svg width="100" height="100"><g transform="translate(10 20) scale(2 3)"><rect width="10" height="10" fill="red"/></g></svg>"#,
    );
    assert!((area(&g) - 600.).abs() < 0.01);
    let min = g
        .vertices
        .iter()
        .fold(Vec2::new(f32::MAX, f32::MAX), |m, v| {
            Vec2::new(m.x.min(v.position.x), m.y.min(v.position.y))
        });
    assert_eq!(min, Vec2::new(10., 20.));
    let circle = mesh(r#"<svg viewBox="0 0 100 100"><circle cx="50" cy="50" r="20"/></svg>"#);
    assert!((area(&circle) - std::f32::consts::PI * 400.).abs() < 6.);
}
#[test]
fn strokes_are_built_before_nonuniform_transform() {
    let g = mesh(
        r#"<svg width="100" height="100"><path transform="scale(2 3)" d="M10 10H20" fill="none" stroke="red" stroke-width="2"/></svg>"#,
    );
    assert!((area(&g) - 120.).abs() < 0.01);
}
#[test]
fn translucent_self_crossing_stroke_has_no_duplicate_alpha_geometry() {
    let g = mesh(
        r#"<svg width="100" height="100"><path d="M10 10L90 90M10 90L90 10" fill="none" stroke="red" stroke-opacity="0.5" stroke-width="10"/></svg>"#,
    );
    // Two perpendicular 80sqrt(2)*10 rectangles minus their 10*10 overlap.
    assert!((area(&g) - (160. * 2f32.sqrt() * 10. - 100.)).abs() < 0.5);
    assert!(g.vertices.iter().all(|v| v.color.a() == 128));
}
#[test]
fn vector_rejects_unsupported_without_changing_raster_profile() {
    for s in [
        r#"<svg viewBox="0 0 10 10"><g opacity="0.5"><rect width="10" height="10"/></g></svg>"#,
        r#"<svg viewBox="0 0 10 10"><path d="M0 0H10" stroke="red" stroke-dasharray="1 2"/></svg>"#,
    ] {
        let d = doc(s);
        assert!(matches!(
            d.tessellate(0.1, false),
            Err(SvgError::Unsupported(_))
        ));
        assert_eq!(d.rasterize(20, 20, false).unwrap().len(), 1600);
    }
    for s in [
        r#"<svg viewBox="0 0 10 10"><text>Hello</text></svg>"#,
        r#"<svg viewBox="0 0 10 10"><path style="filter:url(#soft)" d="M0 0H10"/></svg>"#,
    ] {
        assert!(matches!(
            SvgDocument::parse(s.as_bytes(), 1 << 20),
            Err(SvgError::Unsupported(_))
        ));
    }
}
#[test]
fn dense_intersection_work_is_rejected_before_tessellation() {
    let n = 255;
    let mut d = String::new();
    for i in 0..n {
        let a = (i * 127 % n) as f32 * std::f32::consts::TAU / n as f32;
        d.push_str(&format!(
            "{}{} {}",
            if i == 0 { "M" } else { "L" },
            100. + a.cos() * 90.,
            100. + a.sin() * 90.
        ));
    }
    d.push('Z');
    let s = format!(r#"<svg viewBox="0 0 200 200"><path d="{d}"/></svg>"#);
    assert!(matches!(
        doc(&s).tessellate(0.1, false),
        Err(SvgError::Budget(_))
    ));
    for tolerance in [f32::NAN, 0., -1., f32::INFINITY] {
        assert!(
            doc(r#"<svg viewBox="0 0 1 1"/>"#)
                .tessellate(tolerance, false)
                .is_err()
        );
    }
    assert!(matches!(
        SvgDocument::parse(b"<svg/>", 0),
        Err(SvgError::Budget(_))
    ));
    assert!(
        doc(r#"<svg viewBox="0 0 1 1"/>"#)
            .rasterize(u32::MAX, 1, false)
            .is_err()
    );
}
#[test]
fn raster_matches_direct_locked_backend_and_symbolic_coverage() {
    let s = r#"<svg width="24" height="24" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" fill="red" fill-opacity="0.3"/></svg>"#;
    let d = doc(s);
    let original = d.rasterize(31, 19, false).unwrap();
    let tree = usvg::Tree::from_data(s.as_bytes(), &usvg::Options::default()).unwrap();
    let mut pix = tiny_skia::Pixmap::new(31, 19).unwrap();
    let scale = 19. / 24.;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_row(scale, 0., 0., scale, 6., 0.),
        &mut pix.as_mut(),
    );
    let mut expected = pix.take();
    for p in expected.as_chunks_mut::<4>().0 {
        if p[3] == 0 {
            p[..3].fill(0);
        } else {
            for c in 0..3 {
                p[c] = ((u32::from(p[c]) * 255 + u32::from(p[3]) / 2) / u32::from(p[3])).min(255)
                    as u8;
            }
        }
    }
    assert_eq!(original, expected);
    let mask = d.rasterize(31, 19, true).unwrap();
    for (a, b) in original
        .as_chunks::<4>()
        .0
        .iter()
        .zip(mask.as_chunks::<4>().0)
    {
        assert_eq!(a[3], b[3]);
        assert_eq!(&b[..3], &[255; 3]);
    }
}
#[test]
fn source_order_and_original_colors_are_preserved() {
    let g = mesh(
        r#"<svg width="10" height="10"><rect width="10" height="10" fill="red"/><rect width="5" height="5" fill="blue"/></svg>"#,
    );
    assert_eq!(
        g.vertices[g.indices[0] as usize].color,
        Color32::from_rgb(255, 0, 0)
    );
    assert_eq!(
        g.vertices[*g.indices.last().unwrap() as usize].color,
        Color32::from_rgb(0, 0, 255)
    );
    assert!(doc(r#"<svg viewBox="0 0 10 10"><rect width="5" height="5" fill="red"/><rect x="5" width="5" height="5" fill="blue"/></svg>"#).validate_symbolic().is_err());
}

#[test]
fn normalized_opacity_and_nested_viewport_clips_are_explicitly_rejected() {
    for source in [
        r#"<svg viewBox="0 0 20 20"><path opacity="0.5" fill="red" stroke="blue" stroke-width="3" d="M2 2H18V18H2Z"/></svg>"#,
        r#"<svg viewBox="0 0 20 20"><svg x="2" y="2" width="5" height="5"><rect width="20" height="20"/></svg></svg>"#,
    ] {
        let document = doc(source);
        assert!(matches!(
            document.tessellate(0.1, false),
            Err(SvgError::Unsupported(_))
        ));
        assert!(document.rasterize(20, 20, false).is_ok());
    }
}

#[test]
fn closed_path_followed_by_more_commands_remains_valid() {
    let document = doc(r#"<svg viewBox="0 0 30 30"><path d="M0 0H10V10H0Z L20 0L20 20Z"/></svg>"#);
    let geometry = document.tessellate(0.1, false).unwrap();
    assert!(!geometry.indices.is_empty());
}

#[test]
fn fill_rule_distinguishes_same_orientation_hole_and_nonzero_union() {
    let source = |rule: &str| {
        format!(
            r#"<svg viewBox="0 0 100 100"><path fill-rule="{rule}" d="M0 0H100V100H0Z M25 25H75V75H25Z"/></svg>"#
        )
    };
    let evenodd = mesh(&source("evenodd"));
    let nonzero = mesh(&source("nonzero"));
    assert!((area(&evenodd) - 7500.).abs() < 0.01);
    assert!((area(&nonzero) - 10000.).abs() < 0.01);
    let covers = |g: &VectorGeometry, p: Vec2| {
        g.indices.as_chunks::<3>().0.iter().any(|t| {
            let vertices = t
                .iter()
                .map(|i| g.vertices[*i as usize].position)
                .collect::<Vec<_>>();
            let cross = |a: Vec2, b: Vec2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
            let c = [
                cross(vertices[0], vertices[1]),
                cross(vertices[1], vertices[2]),
                cross(vertices[2], vertices[0]),
            ];
            c.iter().all(|x| *x >= 0.) || c.iter().all(|x| *x <= 0.)
        })
    };
    assert!(!covers(&evenodd, Vec2::new(51., 50.)));
    assert!(covers(&nonzero, Vec2::new(51., 50.)));
}

#[test]
fn gradient_spans_preserve_order_and_compact_vertices() {
    let g = mesh(
        r##"<svg width="100" height="100"><defs><linearGradient id="g"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs><rect width="100" height="100" fill="url(#g)"/><rect width="20" height="20" fill="white"/><rect x="40" width="60" height="100" fill="url(#g)"/></svg>"##,
    );
    assert_eq!(std::mem::size_of::<VectorVertex>(), 12);
    assert_eq!(g.spans.len(), 3);
    assert_eq!(g.spans[1].paint, 0);
    assert!(g.spans[0].paint > 0 && g.spans[2].paint > 0);
    assert_eq!(g.spans.last().unwrap().end as usize, g.indices.len());
    assert!(
        g.vertices.len() <= 12,
        "gradients must not subdivide rectangles"
    );
    assert!(g.gradients.iter().all(VectorGradient::valid));
    assert!(g.byte_len() > g.vertices.len() * 12 + g.indices.len() * 4);
}
#[test]
fn gradient_stop_budget_and_symbolic_rejection() {
    let stops = (0..257)
        .map(|i| format!("<stop offset=\"{}\" stop-color=\"red\"/>", i as f32 / 256.))
        .collect::<String>();
    let d = doc(&format!(
        r##"<svg width="100" height="100"><defs><linearGradient id="g">{stops}</linearGradient></defs><rect width="100" height="100" fill="url(#g)"/></svg>"##
    ));
    assert!(matches!(d.tessellate(0.1, false), Err(SvgError::Budget(_))));
    assert!(d.tessellate(0.1, true).is_err());
}

#[test]
fn gradients_do_not_silently_ignore_unsupported_color_or_radius() {
    for attribute in ["color-interpolation='linearRGB'", "fr='20%'"] {
        let source = format!(
            "<svg width='10' height='10'><defs><radialGradient id='g' {attribute}><stop stop-color='red'/><stop offset='1' stop-color='blue'/></radialGradient></defs><rect width='10' height='10' fill='url(#g)'/></svg>"
        );
        assert!(matches!(
            SvgDocument::parse(source.as_bytes(), 65536),
            Err(SvgError::Unsupported(_))
        ));
    }
}
#[test]
fn gradient_stroke_and_fill_order_share_paint() {
    let g = mesh(
        r##"<svg width="100" height="100"><defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x2="100"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs><path d="M10 10H90V90H10Z" fill="url(#g)" stroke="url(#g)" stroke-width="4"/></svg>"##,
    );
    assert_eq!(g.gradients.len(), 1);
    assert_eq!(g.spans.len(), 1);
    assert_eq!(g.spans[0].end as usize, g.indices.len());
    assert!(
        mesh(r#"<svg width="10" height="10"><rect width="10" height="10"/></svg>"#)
            .spans
            .is_empty()
    );
}

#[test]
fn inline_style_has_same_vector_and_raster_as_attributes() {
    let styled = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" style="display:block;color:#104080">
      <title>style remains ordinary text</title>
      <defs><linearGradient id="accent"><stop offset="0" style="stop-color: #ff5600; stop-opacity:50%"/><stop offset="1" stop-color="#4080ff"/></linearGradient></defs>
      <g style="stroke:currentColor; stroke-width: 1.5; stroke-linecap:round">
        <rect x="2" y="2" width="20" height="20" fill="black" style="FILL:yellow; fill: url(&#35;accent) !IMPORTANT; fill: blue"/>
        <path d="M6 12h12" style="fill:none; stroke-opacity:.5"/>
      </g>
    </svg>"##;
    let attributes = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" display="block" color="#104080">
      <title>style remains ordinary text</title>
      <defs><linearGradient id="accent"><stop offset="0" stop-color="#ff5600" stop-opacity="50%"/><stop offset="1" stop-color="#4080ff"/></linearGradient></defs>
      <g stroke="currentColor" stroke-width="1.5" stroke-linecap="round">
        <rect x="2" y="2" width="20" height="20" fill="url(#accent)"/>
        <path d="M6 12h12" fill="none" stroke-opacity=".5"/>
      </g>
    </svg>"##;
    let a = doc(styled);
    let b = doc(attributes);
    assert_eq!(a.bytes_len(), styled.len());
    assert_eq!(a.view_box(), b.view_box());
    assert_eq!(
        a.rasterize(64, 64, false).unwrap(),
        b.rasterize(64, 64, false).unwrap()
    );
    let a = a.tessellate(0.1, false).unwrap();
    let b = b.tessellate(0.1, false).unwrap();
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.gradients, b.gradients);
    assert_eq!(a.spans, b.spans);
    assert_eq!(
        a.vertices
            .iter()
            .map(|v| (v.position, v.color))
            .collect::<Vec<_>>(),
        b.vertices
            .iter()
            .map(|v| (v.position, v.color))
            .collect::<Vec<_>>()
    );
    assert!(!a.gradients.is_empty());
}

#[test]
fn inline_style_keeps_the_profile_strict_and_bounded() {
    let wrap = |style: &str| {
        format!(r#"<svg viewBox="0 0 24 24"><rect width="24" height="24" style="{style}"/></svg>"#)
    };
    for value in [
        "mask:url(#x)",
        "filter:url(#x)",
        "background:red",
        "--theme:red",
        "fill:url(https://example.invalid/red.svg#paint)",
        "stroke-width:bad",
        "fill:url(#missing)",
        "fill:red!important!",
        "fill:red /* comment */",
    ] {
        assert!(
            SvgDocument::parse(wrap(value).as_bytes(), 1 << 20).is_err(),
            "{value}"
        );
    }
    assert!(matches!(
        SvgDocument::parse(wrap(&"fill:red;".repeat(33)).as_bytes(), 1 << 20),
        Err(SvgError::Budget(_))
    ));
    assert!(matches!(
        SvgDocument::parse(wrap(&" ".repeat(4097)).as_bytes(), 1 << 20),
        Err(SvgError::Budget(_))
    ));
    let no_style = br#"<svg viewBox="0 0 24 24"><title>This text says style</title></svg>"#;
    assert!(matches!(
        super::validation::normalize_svg(no_style).unwrap().0,
        std::borrow::Cow::Borrowed(_)
    ));
    let d = doc(&wrap("fill:red; opacity:.5"));
    assert!(d.rasterize(24, 24, false).is_ok());
    assert!(matches!(
        d.tessellate(0.1, false),
        Err(SvgError::Unsupported(_))
    ));
}
