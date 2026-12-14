#![cfg(not(target_arch = "wasm32"))]

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;

const CIRCUIT: &[u8] = include_bytes!("fixtures/svg_circuit.svg");
const MAX: u64 = cell_graphics::svg::MAX_SOURCE_BYTES as u64;

fn image(destination: &ProjectEntryRef, name: &str, bytes: &[u8]) -> ProjectDocumentResourceImport {
    ProjectDocumentResourceImport::raw_image(
        ProjectImportFile {
            name: name.into(),
            bytes: bytes.into(),
        },
        destination,
        SystemIdGenerator.generate(),
        SystemIdGenerator.generate(),
    )
    .unwrap()
}

async fn read(
    port: &dyn ProjectDocumentSessionPort,
    asset: db::AssetId,
    revision: db::AssetRevisionId,
) -> ProjectResourceBlob {
    port.read_document_blob(
        ProjectResourceBlobRequest {
            project: port.manifest().project_id,
            asset,
            revision,
            role: "content".into(),
            max_bytes: MAX,
            expected_project_revision: Some(port.current_revision().unwrap()),
        },
        OperationContext::default().with_budget(MAX),
    )
    .await
    .unwrap()
}

#[test]
fn document_project_import_rejects_invalid_svg_atomically_and_cold_reopens_original() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("Circuit.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("host"));
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                name: "SVG resource fixture".into(),
                locator: Some(locator.clone()),
            })
            .await
            .unwrap();
        let project = session.manifest().project_id;
        let root = ProjectEntryRef::Project { id: project };
        let before = session.current_revision().unwrap();
        let valid = image(&root, "Circuit.SVG", CIRCUIT);
        let (asset, asset_revision) = (valid.asset.id, valid.revision);

        let error = session
            .execute_project_command(
                before,
                SystemIdGenerator.generate(),
                ProjectCommand::ImportDocumentResources {
                    resources: vec![
                        valid.clone(),
                        image(&root, "Broken.svg", b"<svg><image/></svg>"),
                    ],
                },
            )
            .await
            .unwrap_err();
        assert!(error.to_string().contains("Broken.svg"), "{error}");
        assert!(error.to_string().contains("unsupported SVG"), "{error}");
        assert_eq!(session.current_revision().unwrap(), before);
        for source in [ProjectDocumentSource::Author, ProjectDocumentSource::Saved] {
            assert!(
                session
                    .list_project_documents(source, None, 8)
                    .await
                    .unwrap()
                    .assets
                    .is_empty()
            );
        }

        let command = ProjectCommand::ImportDocumentResources {
            resources: vec![valid],
        };
        let id = SystemIdGenerator.generate();
        let ticket = session
            .project_command_result_ticket(before, id, &command)
            .unwrap();
        let result = session
            .execute_project_command(before, id, command)
            .await
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let imported = read(session.as_ref(), asset, asset_revision).await;
        assert_eq!(imported.bytes, CIRCUIT);
        assert_eq!(imported.blob, db::BlobId::for_bytes(CIRCUIT));
        drop(session);
        drop(provider);

        let reader_provider =
            DesktopProjectStoreProvider::with_user_state_root(temp.path().join("reader"));
        let reader = reader_provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(reader.current_revision().unwrap(), result.revision);
        assert!(matches!(
            reader.query_command_result(ticket).await.unwrap(),
            ProjectDocumentCommandOutcome::Synced { .. }
        ));
        let record = reader
            .read_project_document_metadata(ProjectDocumentSource::Saved, asset)
            .await
            .unwrap();
        assert_eq!(record.kind, db::AssetKind::Image);
        assert_eq!(record.path.as_str(), "Circuit.SVG");
        assert_eq!(record.current_revision, Some(asset_revision));
        let restored = read(reader.as_ref(), asset, asset_revision).await;
        assert_eq!(restored.bytes, CIRCUIT);
        assert_eq!(restored.blob, imported.blob);
        let doc = cell_graphics::svg::SvgDocument::parse(&restored.bytes, 1 << 20).unwrap();
        assert_eq!(doc.size(), (192, 112));
        assert!(!doc.tessellate(0.25, false).unwrap().indices.is_empty());
    })
}
