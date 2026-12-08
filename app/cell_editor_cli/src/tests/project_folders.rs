//! Thin CLI lowering only. Recording transport does not execute a Core query.
use super::*;
use cell_editor_host::automation::{HostKind, Instance};
use cell_project::*;
use std::ffi::OsString;
#[derive(Default)]
struct RecordingReadTransport {
    selected: usize,
    requests: Vec<Request>,
}
impl Transport for RecordingReadTransport {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        panic!("no enumeration")
    }
    fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
        self.selected += 1;
        Ok(Instance {
            schema_id: "cell.automation_instance".into(),
            protocol: 1,
            instance: "00000000-0000-4000-8000-000000000002".into(),
            pid: 1,
            started_unix_ms: 1,
            executable: "recording-read-transport".into(),
            build: "test".into(),
            socket: "test".into(),
            host_kind: HostKind::Gui,
            project: None,
            writable: Some(false),
        })
    }
    fn request(&mut self, _: &Instance, request: ReadRequest) -> Reply {
        request.require_local_read()?;
        self.requests.push(request.into_request());
        Ok(json!({"read_fixture":true}))
    }
    fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
        panic!("read must not wait/retry")
    }
}
fn original_query() -> ProjectFoldersSourceQuery {
    ProjectFoldersSourceQuery {
        project: db::ProjectId::from_bytes([1; 16]).unwrap(),
        expected_revision: ProjectRevision::new(17),
        expected_cursor: ProjectEditCursor {
            session: ProjectEditSessionId::from_bytes([2; 16]).unwrap(),
            seq: 23,
        },
        source: ProjectFoldersSource::Author,
    }
}
fn run_case(words: &[&str], body: Value, transport: &mut RecordingReadTransport) -> CliOutcome {
    let args = args::parse(words.iter().map(OsString::from)).unwrap();
    run_with_transport(
        args,
        &mut std::io::Cursor::new(serde_json::to_vec(&body).unwrap()),
        transport,
    )
}
#[test]
fn named_folders_source_preserves_original_context_and_saved_means_selected_saved() {
    let original = original_query();
    let mut named_query = serde_json::to_value(&original).unwrap();
    named_query.as_object_mut().unwrap().remove("source");
    for (words, source) in [
        (
            vec![
                "--project",
                "/Volumes/App/codex/recording-only.cell",
                "project",
                "folders",
            ],
            ProjectFoldersSource::Author,
        ),
        (
            vec![
                "--project",
                "/Volumes/App/codex/recording-only.cell",
                "--source",
                "saved",
                "project",
                "folders",
            ],
            ProjectFoldersSource::SelectedSaved,
        ),
    ] {
        let mut transport = RecordingReadTransport::default();
        let result = run_case(&words, json!({"query":named_query}), &mut transport);
        assert_eq!(result.exit_code, 0, "{:?}", result.value);
        assert_eq!(transport.selected, 1);
        assert_eq!(transport.requests.len(), 1);
        let Request::ProjectFoldersSource { query } = &transport.requests[0] else {
            panic!("typed source read required")
        };
        let mut expected = original.clone();
        expected.source = source;
        assert_eq!(*query, expected, "never synthesize latest PR/cursor");
    }
    let mut transport = RecordingReadTransport::default();
    let mut published = original.clone();
    published.source = ProjectFoldersSource::Published;
    let result = run_case(
        &[
            "--project",
            "/Volumes/App/codex/recording-only.cell",
            "--source",
            "saved",
            "request",
        ],
        serde_json::to_value(Request::ProjectFoldersSource {
            query: published.clone(),
        })
        .unwrap(),
        &mut transport,
    );
    assert_eq!(result.exit_code, 0, "{:?}", result.value);
    let Request::ProjectFoldersSource { query } = &transport.requests[0] else {
        panic!("explicit typed read required")
    };
    assert_eq!(
        *query, published,
        "raw explicit Published must survive saved frontend label"
    );
}
#[test]
fn named_folders_rejects_body_source_and_unknown_keys_before_transport() {
    let original = original_query();
    let explicit = serde_json::to_value(&original).unwrap();
    let mut unknown = explicit.clone();
    unknown.as_object_mut().unwrap().remove("source");
    unknown["extra"] = json!(true);
    let mut top_unknown = unknown.clone();
    top_unknown.as_object_mut().unwrap().remove("extra");
    for body in [
        json!({"query":explicit}),
        json!({"query":unknown}),
        json!({"query":top_unknown,"extra":true}),
    ] {
        let mut transport = RecordingReadTransport::default();
        let result = run_case(
            &[
                "--project",
                "/Volumes/App/codex/recording-only.cell",
                "project",
                "folders",
            ],
            body,
            &mut transport,
        );
        assert_eq!(
            result.exit_code,
            output::INVALID_INPUT,
            "{:?}",
            result.value
        );
        assert_eq!(transport.selected, 0);
        assert!(transport.requests.is_empty());
    }
}
