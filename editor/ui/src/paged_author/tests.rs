use super::*;
use crate::layout_document::ChildLink;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;

fn fixture() -> (UiProjectAdapter, AssetId, LayoutDocument, UiNodeId) {
    let mut ids = SequenceIdGenerator::new(0xC012);
    let owner: AssetId = ids.generate();
    let root = UiLayoutNode::new_with_id("OverlayPanel", ids.generate());
    let mut document = LayoutDocument::new("UI pages · 演示", root);
    let title = ids.generate();
    let remaining = (0..33).map(|_| ids.generate()).collect::<Vec<_>>();
    let registry = crate::layout_document::author_registry();
    let slot = document.default_slot(document.root, &registry).unwrap();
    for id in std::iter::once(title).chain(remaining) {
        let mut label = UiLayoutNode::new_with_id("Label", id);
        label.text = "label · 标题".into();
        let root = document.nodes.get_mut(&document.root).unwrap();
        root.children.push(ChildLink {
            public_slot: None,
            child: id,
            slot,
        });
        document.nodes.insert(id, label);
    }
    // Author-visible edge order is independent of the stable ID page order.
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .reverse();
    let behavior = blueprint_editor::behavior::deterministic_initial_behavior::<
        UiBehaviorResource,
        UiBehaviorTarget,
    >(owner.into_raw());
    document.attachment = Some(BehaviorAttachment::from_inline(ids.generate(), behavior));
    document.stylesheet = "Label { color: #FF0000; }".into();
    (
        crate::project_adapter::prepared_test_adapter(),
        owner,
        document,
        title,
    )
}

fn request(owner: AssetId, widget: UiNodeId, text: &str) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(0xC0125).generate(),
        target: crate::widget_ref(owner, widget),
        operation: "ui.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "ui.property_name".parse().unwrap(),
                SemanticValue::Text("text".into()),
            ),
            (
                "ui.property_value".parse().unwrap(),
                SemanticValue::Text(text.into()),
            ),
        ]),
        expected_revision: Some(7),
        dry_run: false,
    }
}

#[test]
fn pages_preserve_canonical_ui_and_separate_opaque_behavior() {
    let (adapter, owner, document, title) = fixture();
    let image = adapter.encode_paged_author(owner, &document).unwrap();
    let canonical = adapter.encode_layout(&document).unwrap();
    assert!(image.widgets.len() >= 2);
    assert!(image.attachment.is_some());
    let mut opaque = image.clone();
    opaque.attachment.as_mut().unwrap()[0].fill(0);
    let target = opaque
        .widget_page(title)
        .unwrap()
        .widgets(owner)
        .unwrap()
        .into_iter()
        .find(|n| n.id == title)
        .unwrap();
    assert_eq!(target, document.nodes[&title]);
    assert!(adapter.decode_paged_author(owner, &opaque).is_err());
    let decoded = adapter.decode_paged_author(owner, &image).unwrap();
    assert_eq!(decoded, document);
    assert_eq!(adapter.encode_layout(&decoded).unwrap(), canonical);
    let bytes = image
        .shell
        .iter()
        .chain(image.widgets.iter().flat_map(|p| &p.chunks))
        .chain(image.attachment.iter().flatten())
        .map(Vec::len)
        .sum::<usize>();
    assert!(
        bytes < canonical.len(),
        "paged={bytes}, canonical={}",
        canonical.len()
    );
}

#[test]
fn exact_document_text_command_rewrites_only_target_page() {
    let (adapter, owner, document, title) = fixture();
    let canonical = adapter.encode_layout(&document).unwrap();
    let source = adapter
        .open_working_state(owner, &canonical)
        .unwrap()
        .unwrap();
    let image = adapter.encode_paged_author(owner, &document).unwrap();
    let index = image
        .widgets
        .iter()
        .position(|group| group.first <= title && title <= group.last)
        .unwrap();
    let page = &image.widgets[index];
    let action = request(owner, title, "edited · 更新");
    crate::owning_working::reset_author_work_stats();
    let change = adapter
        .prepare_paged_property_change(owner, 7, &source, page, &action)
        .unwrap();
    let stats = crate::owning_working::author_work_stats();
    crate::owning_working::stop_author_work_stats();
    assert_eq!(
        stats.full_encodes + stats.full_decodes + stats.materializations,
        0
    );
    assert_eq!(change.result.diff.changes.len(), 1);
    assert_eq!(change.result.reverse_diff.changes.len(), 1);
    let replacement = change.replacement.unwrap();
    assert_eq!(
        (replacement.first, replacement.last),
        (page.first, page.last)
    );
    let mut edited = image.clone();
    edited.widgets[index] = replacement;
    assert_eq!(image.shell, edited.shell);
    assert_eq!(image.attachment, edited.attachment);
    assert_eq!(
        image
            .widgets
            .iter()
            .zip(&edited.widgets)
            .filter(|(before, after)| before != after)
            .count(),
        1
    );
    let reopened = adapter.decode_paged_author(owner, &edited).unwrap();
    assert_eq!(reopened.nodes[&title].text, "edited · 更新");
    assert_eq!(
        adapter.encode_layout(&reopened).unwrap(),
        change.candidate.encode()
    );
    assert_eq!(source.encode(), canonical);

    let other = SequenceIdGenerator::new(0xA012).generate();
    let cross_document = request(other, title, "unrelated document");
    assert!(
        adapter
            .prepare_paged_property_change(owner, 7, &source, page, &cross_document)
            .is_err()
    );
    assert!(page.widgets(other).is_err());
    assert_eq!(
        adapter
            .prepare_paged_property_change(owner, 8, &source, page, &action)
            .err()
            .unwrap()
            .code,
        ProjectErrorCode::RevisionConflict
    );
    assert_eq!(
        adapter
            .prepare_paged_property_change(owner, 7, &change.candidate, page, &action)
            .err()
            .unwrap()
            .code,
        ProjectErrorCode::RevisionConflict
    );
    let no_op = request(owner, title, &document.nodes[&title].text);
    let unchanged = adapter
        .prepare_paged_property_change(owner, 7, &source, page, &no_op)
        .unwrap();
    assert!(unchanged.replacement.is_none());
    assert!(Arc::ptr_eq(&unchanged.candidate, &source));
}

#[test]
fn ordinary_name_and_visibility_use_the_same_one_row_write_set() {
    let (adapter, owner, document, node) = fixture();
    let canonical = adapter.encode_layout(&document).unwrap();
    let source = adapter
        .open_working_state(owner, &canonical)
        .unwrap()
        .unwrap();
    let image = adapter.encode_paged_author(owner, &document).unwrap();
    let page = image.widget_page(node).unwrap();
    let initial = page.widgets(owner).unwrap();
    for (name, value) in [
        ("name", SemanticValue::Text("unique_name".into())),
        ("visible", SemanticValue::Bool(false)),
    ] {
        let mut action = request(owner, node, "");
        action.arguments.insert(
            "ui.property_name".parse().unwrap(),
            SemanticValue::Text(name.into()),
        );
        action
            .arguments
            .insert("ui.property_value".parse().unwrap(), value.clone());
        let change = adapter
            .prepare_paged_property_change(owner, 7, &source, page, &action)
            .unwrap();
        let replaced = change.replacement.unwrap();
        assert_eq!(page.first, replaced.first);
        assert_eq!(page.last, replaced.last);
        let updated = replaced.widgets(owner).unwrap();
        assert_eq!(initial.len(), updated.len());
        for (before, after) in initial.iter().zip(updated) {
            assert_eq!(before.id, after.id);
            if after.id == node {
                assert_eq!(crate::property_effect::read(&after, name).unwrap(), value);
            } else {
                assert_eq!(before, &after);
            }
        }
        assert_eq!(change.result.diff.changes.len(), 1);
        assert_eq!(change.result.reverse_diff.changes.len(), 1);
    }
}

#[test]
fn continuations_keep_large_fields_and_reject_reordering() {
    let (adapter, owner, mut document, title) = fixture();
    document.nodes.get_mut(&title).unwrap().text = "X".repeat(UI_AUTHOR_PAGE_MAX_BYTES + 10);
    let mut image = adapter.encode_paged_author(owner, &document).unwrap();
    let index = image
        .widgets
        .iter()
        .position(|page| page.first == title)
        .unwrap();
    assert_eq!(image.widgets[index].last, title);
    assert_eq!(image.widgets[index].chunks.len(), 2);
    assert_eq!(
        adapter.decode_paged_author(owner, &image).unwrap(),
        document
    );
    image.widgets[index].chunks.swap(0, 1);
    assert!(image.widgets[index].widgets(owner).is_err());
}

#[test]
fn project_domain_pages_reopen_with_the_original_author_reducer() {
    let (adapter, owner, document, title) = fixture();
    let bytes = adapter.encode_layout(&document).unwrap();
    let domain: &dyn ProjectDomainAdapter = &adapter;
    let kind = db::AssetKind::Custom("ui".into());
    let mut pages = domain.encode_document_pages(owner, &kind, &bytes).unwrap();
    let state = domain.open_document_pages(owner, &kind, &pages).unwrap();
    assert_eq!(state.encode(), bytes);
    let action = request(owner, title, "Updated through the domain adapter");
    let result = domain
        .prepare_document_page_edit(owner, 7, &state, &pages, &action)
        .unwrap();
    let (index, replacement) = result.replacement.unwrap();
    assert_eq!(
        (replacement.role, replacement.first, replacement.last),
        (
            pages.groups[index].role,
            pages.groups[index].first,
            pages.groups[index].last,
        )
    );
    let mut missing = cell_project::ProjectDocumentPages {
        groups: pages.groups.clone(),
    };
    missing.groups.last_mut().unwrap().chunks = Arc::from([]);
    assert!(domain.open_document_pages(owner, &kind, &missing).is_err());
    assert!(
        domain
            .prepare_document_page_edit(owner, 7, &state, &missing, &action)
            .is_ok()
    );
    pages.groups[index] = replacement;
    let reopened = domain.open_document_pages(owner, &kind, &pages).unwrap();
    assert_eq!(reopened.encode(), result.candidate.encode());
    assert_eq!(result.result.diff.changes.len(), 1);
}

#[test]
fn tree_birth_and_behavior_create_reopen_with_their_original_identities() {
    use cell_project::{ProjectDomainPrepareContext, ProjectEditCursor};
    let mut ids = SequenceIdGenerator::new(0xC017);
    let asset = ids.generate();
    let project = ids.generate();
    let session = ids.generate();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let mut doc = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    doc.attachment = None;
    let root = doc.root;
    let bytes = adapter.encode_layout(&doc).unwrap();
    let kind = db::AssetKind::Custom("ui".into());
    let mut pages = adapter.encode_document_pages(asset, &kind, &bytes).unwrap();
    let mut author = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let mut create = request(asset, root, "");
    create.operation = "ui.widget_create".parse().unwrap();
    create.arguments = BTreeMap::from([
        (
            "ui.widget_kind".parse().unwrap(),
            SemanticValue::Text("VBox".into()),
        ),
        (
            "ui.name".parse().unwrap(),
            SemanticValue::Text("Created".into()),
        ),
    ]);
    let mut ensure = create.clone();
    ensure.operation = "behavior.ensure".parse().unwrap();
    ensure.target = blueprint_editor::behavior::behavior_owner_ref(asset.into_raw());
    ensure.arguments.clear();
    for (seq, mut action) in [create, ensure].into_iter().enumerate() {
        let seq = seq as u64;
        action.expected_revision = Some(seq);
        let context = ProjectDomainPrepareContext::new(
            project,
            asset,
            ids.generate(),
            ProjectEditCursor { session, seq },
        );
        let edit = adapter
            .prepare_document_page_changes(asset, seq, &author, &pages, &action, &context)
            .unwrap();
        assert_eq!(edit.splices.len(), 1);
        let role = if seq == 0 {
            PageRole::Widgets
        } else {
            PageRole::Attachment
        };
        assert!(
            edit.splices[0]
                .insert
                .iter()
                .all(|group| group.role == role as u8)
        );
        for splice in edit.splices.into_iter().rev() {
            pages
                .groups
                .splice(splice.start..splice.start + splice.remove, splice.insert);
        }
        let reopened = adapter.open_document_pages(asset, &kind, &pages).unwrap();
        assert_eq!(reopened.encode(), edit.candidate.encode());
        assert_eq!(
            edit.candidate
                .transition(&edit.result.delta, true)
                .unwrap()
                .encode(),
            author.encode()
        );
        author = reopened;
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires an explicitly selected Saved UI copy and its identities"]
fn roundtrip_selected_saved_ui_copy() {
    let path = std::env::var_os("CELL_UI_PAGED_TEST_SOURCE").unwrap();
    let owner = std::env::var("CELL_UI_PAGED_TEST_ASSET")
        .unwrap()
        .parse()
        .unwrap();
    let title = std::env::var("CELL_UI_PAGED_TEST_WIDGET")
        .unwrap()
        .parse()
        .unwrap();
    let revision = std::env::var("CELL_UI_PAGED_TEST_REVISION")
        .unwrap()
        .parse()
        .unwrap();
    let original = std::fs::read(path).unwrap();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let document = adapter.decode_layout(&original).unwrap();
    let mut image = adapter.encode_paged_author(owner, &document).unwrap();
    let layout_bytes = adapter.encode_layout(&document).unwrap();
    assert_eq!(
        adapter
            .encode_layout(&adapter.decode_paged_author(owner, &image).unwrap())
            .unwrap(),
        layout_bytes
    );
    let kind = db::AssetKind::Custom("ui".into());
    let groups = adapter
        .encode_document_pages(owner, &kind, &original)
        .unwrap();
    assert!(
        groups
            .groups
            .iter()
            .any(|g| g.role == PageRole::GraphInventory as u8)
    );
    assert_eq!(
        adapter
            .open_document_pages(owner, &kind, &groups)
            .unwrap()
            .encode(),
        layout_bytes
    );
    let mut moved = document.clone();
    let blueprint_definition::BehaviorSource::Inline { definition } =
        &mut moved.attachment.as_mut().unwrap().source
    else {
        panic!("expected private graphs")
    };
    let row = definition
        .graphs
        .iter_mut()
        .find_map(|g| g.data.presentation.nodes.values_mut().next())
        .unwrap();
    row.position[0] += 1.0;
    let moved_bytes = adapter.encode_layout(&moved).unwrap();
    let moved_pages = adapter
        .encode_document_pages(owner, &kind, &moved_bytes)
        .unwrap();
    let edits = cell_project::ProjectDocumentPageSplice::between(&groups, moved_pages);
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].remove, 1);
    assert_eq!(edits[0].insert.len(), 1);
    assert_eq!(edits[0].insert[0].role, 6);
    let widget_bytes = image
        .widgets
        .iter()
        .flat_map(|p| &p.chunks)
        .map(Vec::len)
        .sum::<usize>();
    let attachment_bytes = image
        .attachment
        .iter()
        .flatten()
        .map(Vec::len)
        .sum::<usize>();
    let shell_bytes = image.shell.iter().map(Vec::len).sum::<usize>();
    let source = adapter
        .open_working_state(owner, &original)
        .unwrap()
        .unwrap();
    let original_title = &document.node(title).unwrap().text;
    let next_text = format!("{original_title} · 分页验证");
    let mut command = request(owner, title, &next_text);
    command.expected_revision = Some(revision);
    let index = image
        .widgets
        .iter()
        .position(|group| group.first <= title && title <= group.last)
        .unwrap();
    let page = &image.widgets[index];
    let change = adapter
        .prepare_paged_property_change(owner, revision, &source, page, &command)
        .unwrap();
    let replacement = change.replacement.unwrap();
    println!(
        "widgets={} groups={} canonical_bytes={} widget_bytes={} shell_bytes={} attachment_bytes={} replacement_chunks={} replacement_bytes={}",
        document.nodes.len(),
        image.widgets.len(),
        layout_bytes.len(),
        widget_bytes,
        shell_bytes,
        attachment_bytes,
        replacement.chunks.len(),
        replacement.chunks.iter().map(Vec::len).sum::<usize>()
    );
    image.widgets[index] = replacement;
    let reopened = adapter.decode_paged_author(owner, &image).unwrap();
    assert_eq!(reopened.nodes[&title].text, next_text);
    assert_eq!(
        adapter.encode_layout(&reopened).unwrap(),
        change.candidate.encode()
    );
    assert_eq!(change.result.diff.changes.len(), 1);
    assert_eq!(change.result.reverse_diff.changes.len(), 1);
}
