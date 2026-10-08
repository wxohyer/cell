use super::*;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn explicit_author_document_never_falls_back_to_saved_and_rejects_other_whole_owner() {
    let (saved, proof, lease) = crate::material_overlay::author_tests::fixture(true);
    let (_, mut doc) = MaterialDocument::new();
    doc.data = Some(Arc::new(MaterialPreviewData {
        material: saved,
        model: None,
    }));
    let source = MaterialPreviewInput {
        source: MaterialPreviewSource::Author(proof.clone()),
        model: None,
    };
    doc.set_material_source(lease, Ok(source.clone()));
    assert_eq!(
        doc.preview_source_status().kind,
        MaterialPreviewSourceKind::Author
    );
    // Even without a scalar overlay, a source cannot cross an already bound view lease.
    doc.set_material_overlay(
        MaterialPreviewLease {
            view_generation: lease.view_generation + 1,
            ..lease
        },
        Ok(None),
    );
    assert!(!doc.preview_source_status().eligible);
    doc.set_material_overlay(lease, Ok(None));
    let q = crate::material_overlay::QualifiedMaterialAuthor::from_author_snapshot(&proof, lease)
        .unwrap();
    let candidate = crate::material_overlay::author_tests::candidate(&proof);
    doc.set_material_overlay(
        lease,
        Ok(Some(q.overlay_author(&candidate, proof.key()).unwrap())),
    );
    assert!(doc.preview_source_status().eligible);
    let other = Arc::new(proof.as_ref().clone());
    doc.set_material_source(
        lease,
        Ok(MaterialPreviewInput {
            source: MaterialPreviewSource::Author(other),
            model: None,
        }),
    );
    assert!(!doc.preview_source_status().eligible);
    doc.set_material_source(lease, Err("dependency permission was retired".into()));
    assert_eq!(
        doc.preview_source_status().kind,
        MaterialPreviewSourceKind::Unavailable
    );
    assert!(
        doc.data.is_some(),
        "a retained saved DTO must not become an implicit fallback"
    );
    assert_eq!(
        proof.material().model.base_parameters().unwrap(),
        candidate.parameters
    );
}
use crate::material_overlay::QualifiedMaterialAuthor;

#[test]
fn source_status_distinguishes_saved_author_draft_submitted_and_ineligible_closure() {
    let (base, author, lease) = crate::material_overlay::tests::fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let mut candidate = crate::material_overlay::tests::candidate(&author);
    let (_, mut document) = MaterialDocument::new();
    document.data = Some(Arc::new(MaterialPreviewData {
        material: base.clone(),
        model: None,
    }));
    assert_eq!(
        document.preview_source_status().kind,
        MaterialPreviewSourceKind::Saved
    );
    for kind in [
        MaterialPreviewSourceKind::Author,
        MaterialPreviewSourceKind::Draft,
        MaterialPreviewSourceKind::Submitted,
    ] {
        candidate.kind = kind;
        candidate.generation += 1;
        document.set_material_overlay(lease, Ok(Some(qualified.overlay(&candidate).unwrap())));
        let status = document.preview_source_status();
        assert_eq!(status.kind, kind);
        assert!(status.eligible);
        assert_eq!(status.version, Some(candidate.version));
    }
    document.set_material_overlay(lease, Err("纹理闭包发生变化，等待正式作者资源加载".into()));
    let status = document.preview_source_status();
    assert_eq!(status.kind, MaterialPreviewSourceKind::Unavailable);
    assert!(!status.eligible);
    assert!(status.reason.unwrap().contains("纹理闭包"));
    document.set_material_overlay(
        MaterialPreviewLease {
            view_generation: 99,
            ..lease
        },
        Ok(Some(qualified.overlay(&candidate).unwrap())),
    );
    assert_eq!(
        document.preview_source_status().kind,
        MaterialPreviewSourceKind::Unavailable
    );
    document.set_material_overlay(lease, Ok(None));
    assert_eq!(
        document.preview_source_status().kind,
        MaterialPreviewSourceKind::Saved
    );
    assert_eq!(
        base.materials[&base.root].model.base_parameters(),
        Some(crate::material_overlay::tests::candidate(&author).parameters)
    );
}

#[test]
fn unchanged_updates_do_not_reset_terminal_render_error_or_claim_gpu_completion() {
    let (base, author, lease) = crate::material_overlay::tests::fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let candidate = crate::material_overlay::tests::candidate(&author);
    let (_, mut document) = MaterialDocument::new();
    document.data = Some(Arc::new(MaterialPreviewData {
        material: base,
        model: None,
    }));
    let overlay = qualified.overlay(&candidate).unwrap();
    document.set_material_overlay(lease, Ok(Some(overlay.clone())));
    document.render_error = Some("unsupported render role".into());
    document.set_material_overlay(lease, Ok(Some(overlay)));
    assert!(!document.preview_source_status().eligible);
    assert_eq!(
        document.render_error.as_deref(),
        Some("unsupported render role")
    );
}
