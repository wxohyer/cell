use super::*;
fn color() -> TextureDescriptor {
    TextureDescriptor {
        format: TextureFormat::Rgba16Float,
        extent: Extent {
            width: 64,
            height: 64,
            layers: 1,
        },
        samples: 1,
        mip_levels: 1,
        usages: [
            TextureUsage::ColorAttachment,
            TextureUsage::Sampled,
            TextureUsage::CopySource,
        ]
        .into(),
    }
}
fn texture(g: &mut GraphBuilder) -> TextureHandle {
    g.texture(color(), ResourceLifetime::Transient, false)
        .unwrap()
}
fn write(g: &mut GraphBuilder, p: PassId, h: TextureHandle) -> TextureHandle {
    g.write_texture(
        p,
        h,
        color().binding(TextureUsage::ColorAttachment),
        WriteMode::Discard,
    )
    .unwrap()
}
fn read(g: &mut GraphBuilder, p: PassId, h: TextureHandle) {
    g.read_texture(p, h, color().binding(TextureUsage::Sampled))
        .unwrap();
}
#[test]
fn topology_is_dependency_driven_and_dead_feature_is_culled() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let unused = texture(&mut g);
    let display = g.pass("display", true).unwrap();
    let mesh = g.pass("mesh", false).unwrap();
    let dead = g.pass("disabled FX", false).unwrap();
    let a = write(&mut g, mesh, a);
    read(&mut g, display, a);
    write(&mut g, dead, unused);
    let c = g.compile().unwrap();
    assert_eq!(
        c.passes.iter().map(|p| p.id).collect::<Vec<_>>(),
        [mesh, display]
    );
    assert_eq!(c.culled, [dead]);
    assert_eq!(c.resources.len(), 1);
}
#[test]
fn uninitialized_preserve_and_read_fail_atomically() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let p = g.pass("draw", true).unwrap();
    assert!(matches!(
        g.read_texture(p, a, color().binding(TextureUsage::Sampled)),
        Err(GraphError::UninitializedRead { .. })
    ));
    assert!(matches!(
        g.write_texture(
            p,
            a,
            color().binding(TextureUsage::ColorAttachment),
            WriteMode::Preserve
        ),
        Err(GraphError::UninitializedRead { .. })
    ));
    let a = write(&mut g, p, a);
    g.export_texture(a).unwrap();
    assert!(g.compile().is_ok());
}
#[test]
fn rejects_cycles_including_dead_branches() {
    let mut g = GraphBuilder::default();
    let a = g.pass("a", true).unwrap();
    let b = g.pass("b", false).unwrap();
    g.depends_on(a, b).unwrap();
    g.depends_on(b, a).unwrap();
    assert_eq!(
        g.compile().unwrap_err(),
        GraphError::Cycle { passes: vec![0, 1] }
    );
}
#[test]
fn rejects_foreign_handle_and_conflicting_writer() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let p = g.pass("a", true).unwrap();
    let q = g.pass("b", false).unwrap();
    write(&mut g, p, a);
    assert!(matches!(
        g.write_texture(
            q,
            a,
            color().binding(TextureUsage::ColorAttachment),
            WriteMode::Discard
        ),
        Err(GraphError::ConflictingWrite { .. })
    ));
    let mut other = GraphBuilder::default();
    let foreign = texture(&mut other);
    assert_eq!(g.export_texture(foreign), Err(GraphError::ForeignHandle));
}
#[test]
fn texture_format_size_samples_and_usage_are_checked() {
    let mut g = GraphBuilder::default();
    let h = texture(&mut g);
    let p = g.pass("draw", true).unwrap();
    let b = color().binding(TextureUsage::ColorAttachment);
    for invalid in [
        TextureBinding {
            format: TextureFormat::Rgba8Unorm,
            ..b
        },
        TextureBinding { samples: 4, ..b },
        TextureBinding {
            extent: Extent {
                width: 1,
                ..b.extent
            },
            ..b
        },
        TextureBinding {
            usage: TextureUsage::Storage,
            ..b
        },
    ] {
        assert!(matches!(
            g.write_texture(p, h, invalid, WriteMode::Discard),
            Err(GraphError::BindingMismatch { .. })
        ));
    }
    let mut d = color();
    d.format = TextureFormat::Depth32Float;
    assert!(matches!(
        g.texture(d, ResourceLifetime::Transient, false),
        Err(GraphError::InvalidDescriptor { .. })
    ));
}
#[test]
fn transient_reuse_requires_disjoint_intervals_and_exact_descriptor() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let b = texture(&mut g);
    let c = texture(&mut g);
    let p = g.pass("first", true).unwrap();
    let q = g.pass("consume first / second", true).unwrap();
    let r = g.pass("third", true).unwrap();
    let a = write(&mut g, p, a);
    read(&mut g, q, a);
    write(&mut g, q, b);
    write(&mut g, r, c);
    let compiled = g.compile().unwrap();
    assert_eq!(compiled.transient_slots.len(), 2);
    assert_eq!(
        compiled.resources[0].transient_slot,
        compiled.resources[2].transient_slot
    );
    assert_ne!(
        compiled.resources[0].transient_slot,
        compiled.resources[1].transient_slot
    );
    let mut d = color();
    d.extent.width = 32;
    let h = g
        .texture(d.clone(), ResourceLifetime::Transient, false)
        .unwrap();
    let s = g.pass("other size", true).unwrap();
    g.write_texture(
        s,
        h,
        d.binding(TextureUsage::ColorAttachment),
        WriteMode::Discard,
    )
    .unwrap();
    assert_eq!(g.compile().unwrap().transient_slots.len(), 3);
}
#[test]
fn external_persistent_and_history_never_enter_transient_pool() {
    let mut g = GraphBuilder::default();
    for lifetime in [
        ResourceLifetime::External,
        ResourceLifetime::Persistent,
        ResourceLifetime::History,
    ] {
        let h = g.texture(color(), lifetime, true).unwrap();
        g.export_texture(h).unwrap();
    }
    let c = g.compile().unwrap();
    assert_eq!(c.resources.len(), 3);
    assert!(c.transient_slots.is_empty());
    assert!(c.resources.iter().all(|r| r.transient_slot.is_none()));
}
#[test]
fn version_reads_complete_before_successor_even_when_declared_later() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let init = g.pass("init", false).unwrap();
    let overwrite = g.pass("overwrite", true).unwrap();
    let late_reader = g.pass("reader", true).unwrap();
    let a = write(&mut g, init, a);
    let next = write(&mut g, overwrite, a);
    read(&mut g, late_reader, a);
    g.export_texture(next).unwrap();
    assert_eq!(
        g.compile()
            .unwrap()
            .passes
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [init, late_reader, overwrite]
    );
}
#[test]
fn discarded_content_and_dead_readers_do_not_keep_producers_alive() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let init = g.pass("unused init", false).unwrap();
    let reader = g.pass("unused reader", false).unwrap();
    let overwrite = g.pass("overwrite", true).unwrap();
    let a = write(&mut g, init, a);
    read(&mut g, reader, a);
    write(&mut g, overwrite, a);
    let c = g.compile().unwrap();
    assert_eq!(c.passes.len(), 1);
    assert_eq!(c.passes[0].id, overwrite);
}
#[test]
fn preserve_keeps_previous_content_and_rejects_same_pass_feedback() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let init = g.pass("init", false).unwrap();
    let overlay = g.pass("FX", true).unwrap();
    let a = write(&mut g, init, a);
    assert!(matches!(
        g.read_texture(init, a, color().binding(TextureUsage::Sampled)),
        Err(GraphError::SamePassHazard { .. })
    ));
    g.write_texture(
        overlay,
        a,
        color().binding(TextureUsage::ColorAttachment),
        WriteMode::Preserve,
    )
    .unwrap();
    assert_eq!(g.compile().unwrap().passes.len(), 2);
}
#[test]
fn output_version_cannot_be_overwritten_and_present_requires_import() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let p = g.pass("draw", false).unwrap();
    let a = write(&mut g, p, a);
    assert!(matches!(
        g.present(a),
        Err(GraphError::InvalidOutput { .. })
    ));
    g.export_texture(a).unwrap();
    let q = g.pass("later", false).unwrap();
    write(&mut g, q, a);
    assert!(matches!(g.compile(), Err(GraphError::InvalidOutput { .. })));
}
#[test]
fn exported_transient_stays_alive_until_submission_end() {
    let mut g = GraphBuilder::default();
    let a = texture(&mut g);
    let b = texture(&mut g);
    let p = g.pass("export", false).unwrap();
    let q = g.pass("later", true).unwrap();
    let a = write(&mut g, p, a);
    write(&mut g, q, b);
    g.export_texture(a).unwrap();
    let c = g.compile().unwrap();
    assert_eq!(c.resources[0].last, c.passes.len());
    assert_eq!(c.transient_slots.len(), 2);
}
#[test]
fn signature_ignores_graph_identity_and_changes_with_structure() {
    fn make(samples: u32) -> GraphSignature {
        let mut g = GraphBuilder::default();
        let mut d = color();
        d.samples = samples;
        let a = g
            .texture(d.clone(), ResourceLifetime::Transient, false)
            .unwrap();
        let p = g.pass("mesh", true).unwrap();
        g.write_texture(
            p,
            a,
            d.binding(TextureUsage::ColorAttachment),
            WriteMode::Discard,
        )
        .unwrap();
        g.compile().unwrap().signature
    }
    assert_eq!(make(1), make(1));
    assert_ne!(make(1), make(4));
}
#[test]
fn buffer_ranges_access_and_limits_are_bounded() {
    let mut g = GraphBuilder::new(GraphLimits {
        resources: 1,
        passes: 1,
        accesses: 2,
    });
    let h = g
        .buffer(
            BufferDescriptor {
                bytes: 64,
                usages: [BufferUsage::CopyDestination, BufferUsage::Readback].into(),
            },
            ResourceLifetime::Transient,
            false,
        )
        .unwrap();
    let p = g.pass("readback copy", true).unwrap();
    assert_eq!(g.pass("excess", false), Err(GraphError::LimitExceeded));
    let b = BufferBinding {
        offset: 48,
        bytes: 32,
        usage: BufferUsage::CopyDestination,
    };
    assert!(matches!(
        g.write_buffer(p, h, b, WriteMode::Discard),
        Err(GraphError::BindingMismatch { .. })
    ));
    let h = g
        .write_buffer(
            p,
            h,
            BufferBinding {
                offset: 0,
                bytes: 64,
                ..b
            },
            WriteMode::Discard,
        )
        .unwrap();
    g.export_buffer(h).unwrap();
    assert!(g.compile().is_ok());
}
#[test]
fn attachment_shape_must_match_within_pass() {
    let mut g = GraphBuilder::default();
    let h = texture(&mut g);
    let mut depth = color();
    depth.format = TextureFormat::Depth32Float;
    depth.extent.width = 32;
    depth.usages = [TextureUsage::DepthAttachment].into();
    let d = g
        .texture(depth.clone(), ResourceLifetime::Transient, false)
        .unwrap();
    let p = g.pass("mesh", true).unwrap();
    write(&mut g, p, h);
    assert!(matches!(
        g.write_texture(
            p,
            d,
            depth.binding(TextureUsage::DepthAttachment),
            WriteMode::Discard
        ),
        Err(GraphError::BindingMismatch { .. })
    ));
}
#[test]
fn partial_buffer_write_does_not_initialize_untouched_bytes() {
    let mut g = GraphBuilder::default();
    let h = g
        .buffer(
            BufferDescriptor {
                bytes: 64,
                usages: [BufferUsage::Storage].into(),
            },
            ResourceLifetime::Transient,
            false,
        )
        .unwrap();
    let p = g.pass("compute", true).unwrap();
    assert!(matches!(
        g.write_buffer(
            p,
            h,
            BufferBinding {
                offset: 0,
                bytes: 32,
                usage: BufferUsage::Storage
            },
            WriteMode::Discard
        ),
        Err(GraphError::InvalidAccess { .. })
    ));
}
#[test]
fn mesh_fx_display_editor_chain_has_one_versioned_hdr_and_imported_output() {
    let mut g = GraphBuilder::default();
    let hdr = texture(&mut g);
    let mut dd = color();
    dd.format = TextureFormat::Depth32Float;
    dd.usages = [TextureUsage::DepthAttachment].into();
    let depth = g
        .texture(dd.clone(), ResourceLifetime::Transient, false)
        .unwrap();
    let mut od = color();
    od.format = TextureFormat::Rgba8UnormSrgb;
    od.usages = [TextureUsage::ColorAttachment, TextureUsage::Present].into();
    let output = g
        .texture(od.clone(), ResourceLifetime::External, false)
        .unwrap();
    let mesh = g.pass("mesh", false).unwrap();
    let hdr = write(&mut g, mesh, hdr);
    let depth = g
        .write_texture(
            mesh,
            depth,
            dd.binding(TextureUsage::DepthAttachment),
            WriteMode::Discard,
        )
        .unwrap();
    let fx = g.pass("fx", false).unwrap();
    g.read_texture(fx, depth, dd.binding(TextureUsage::DepthAttachment))
        .unwrap();
    let hdr = g
        .write_texture(
            fx,
            hdr,
            color().binding(TextureUsage::ColorAttachment),
            WriteMode::Preserve,
        )
        .unwrap();
    let display = g.pass("display", false).unwrap();
    read(&mut g, display, hdr);
    let output = g
        .write_texture(
            display,
            output,
            od.binding(TextureUsage::ColorAttachment),
            WriteMode::Discard,
        )
        .unwrap();
    let editor = g.pass("editor", false).unwrap();
    let output = g
        .write_texture(
            editor,
            output,
            od.binding(TextureUsage::ColorAttachment),
            WriteMode::Preserve,
        )
        .unwrap();
    g.present(output).unwrap();
    let c = g.compile().unwrap();
    assert_eq!(
        c.passes.iter().map(|p| p.id).collect::<Vec<_>>(),
        [mesh, fx, display, editor]
    );
    assert_eq!(c.transient_slots.len(), 2);
    assert_eq!(c.resources.len(), 3);
    assert!(c.resources[2].transient_slot.is_none());
}
