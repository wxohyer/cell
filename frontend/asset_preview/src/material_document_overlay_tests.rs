use super::*;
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
