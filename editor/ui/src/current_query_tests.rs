use super::*;
use crate::layout_document::ChildLink;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectDomainAdapter, ProjectDomainAssetReference, ProjectDomainPreparationBudget,
};

#[derive(Default)]
struct ReadMeter {
    work: u64,
    stage: u64,
    resident: u64,
}
impl ProjectDomainPreparationBudget for ReadMeter {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        self.work += w;
        self.stage += s;
        self.resident += r;
        Ok(())
    }
}
struct Fixture {
    project: db::ProjectId,
    asset: AssetId,
    adapter: crate::UiProjectAdapter,
    doc: LayoutDocument,
}
fn fixture(count: usize) -> Fixture {
    let mut ids = SequenceIdGenerator::new(9_972_000);
    let project = ids.generate();
    let asset = ids.generate();
    let adapter = crate::UiProjectAdapter::new();
    let mut doc = adapter
        .decode_layout(&adapter.create_document(asset).unwrap())
        .unwrap();
    doc.attachment = None;
    let slot = cell_ui_eui::with_author_registry(|reg| doc.default_slot(doc.root, reg)).unwrap();
    let root = doc.root;
    for i in 1..count {
        let id = ids.generate();
        let mut node = UiLayoutNode::new_with_id("Label", id);
        node.name = format!("read-{i}");
        node.text = format!("页面 {i}");
        doc.nodes.get_mut(&root).unwrap().children.push(ChildLink {
            child: id,
            slot,
            public_slot: None,
        });
        doc.nodes.insert(id, node);
    }
    Fixture {
        project,
        asset,
        adapter,
        doc,
    }
}
#[test]
fn current_widget_page_matches_complete_source_at_one_and_seven_hundred() {
    for count in [1, 700] {
        let f = fixture(count);
        let mut meter = ReadMeter::default();
        f.adapter.prepare_environment(&mut meter).unwrap();
        let raw = f.adapter.encode_layout(&f.doc).unwrap();
        let owner = f
            .adapter
            .open_working_state(f.asset, &raw)
            .unwrap()
            .unwrap();
        let complete = f
            .adapter
            .query_snapshot_with_project(f.project, f.asset, &raw, 17)
            .unwrap();
        let scope = if count == 1 {
            f.doc.root
        } else {
            f.doc.nodes[&f.doc.root].children[127].child
        };
        let reference = crate::widget_ref(f.asset, scope);
        for (scope, offset, limit) in [
            (Some(reference.clone()), 0, 1),
            (None, 0, 4096),
            (None, 3, 7),
        ] {
            let query = SemanticQuery {
                scope,
                kinds: BTreeSet::from(["ui.widget.layout".parse().unwrap()]),
                limit: Some(limit),
                ..Default::default()
            };
            let mut expected = complete.clone();
            cell_project::filter_domain_snapshot(&mut expected, &query).unwrap();
            let total = expected.nodes.len();
            reset_author_work_stats();
            let (mut actual, matched) = f
                .adapter
                .query_working_page(
                    f.project,
                    f.asset,
                    17,
                    owner.as_ref(),
                    &query,
                    offset,
                    limit as usize,
                    None,
                    &mut meter,
                )
                .unwrap()
                .unwrap();
            let work = author_work_stats();
            stop_author_work_stats();
            assert_eq!(
                (work.full_decodes, work.full_encodes, work.materializations),
                (0, 0, 0)
            );
            assert_eq!(matched, total);
            actual.canonicalize_metadata();
            assert_eq!(
                actual.nodes,
                expected
                    .nodes
                    .into_iter()
                    .skip(offset)
                    .take(limit as usize)
                    .collect::<Vec<_>>()
            );
        }
        let projection = Projection {
            properties: Some(BTreeSet::from(["ui.name".parse().unwrap()])),
            ..Default::default()
        };
        let basic = SemanticQuery {
            scope: Some(reference),
            ..Default::default()
        };
        let (actual, total) = f
            .adapter
            .query_working_page(
                f.project,
                f.asset,
                17,
                owner.as_ref(),
                &basic,
                0,
                4096,
                Some(&projection),
                &mut meter,
            )
            .unwrap()
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(actual.nodes[0].properties.len(), 1);
        assert_eq!(actual.nodes[0].label, f.doc.nodes[&scope].name);
        assert_eq!(
            actual.nodes[0].properties["ui.name"].value,
            SemanticValue::Text(f.doc.nodes[&scope].name.clone())
        );
        assert!(actual.nodes[0].affordances.is_empty());
        assert!(actual.nodes[0].relations.is_empty());
        let mut schema_only = projection;
        schema_only.schema_only = true;
        let (actual, total) = f
            .adapter
            .query_working_page(
                f.project,
                f.asset,
                17,
                owner.as_ref(),
                &basic,
                0,
                4096,
                Some(&schema_only),
                &mut meter,
            )
            .unwrap()
            .unwrap();
        assert_eq!((actual.nodes.len(), total), (0, 0));
        assert!(meter.work > 0 && meter.stage > 0 && meter.resident > 0);
    }
}

#[test]
fn source_dependent_ui_read_requires_original_descriptor_resolver() {
    let mut f = fixture(2);
    let mut ids = SequenceIdGenerator::new(3_774_000);
    let id = f.doc.nodes[&f.doc.root].children[0].child;
    let n = f.doc.nodes.get_mut(&id).unwrap();
    n.tag = crate::resource_instance::RESOURCE_INSTANCE_TAG.into();
    n.text.clear();
    n.resource_instance = Some(crate::resource_instance::UiResourceInstance {
        instance: ids.generate(),
        resource: ProjectDomainAssetReference {
            asset: ids.generate(),
            expected_kind: Some(db::AssetKind::Custom("ui".into())),
            pinned_revision: None,
        },
        properties: Default::default(),
    });
    let mut meter = ReadMeter::default();
    f.adapter.prepare_environment(&mut meter).unwrap();
    let raw = f.adapter.encode_layout(&f.doc).unwrap();
    let owner = f
        .adapter
        .open_working_state(f.asset, &raw)
        .unwrap()
        .unwrap();
    assert!(
        !f.adapter
            .supports_independent_working_read(f.asset, owner.as_ref())
    );
    assert!(
        f.adapter
            .query_working_page(
                f.project,
                f.asset,
                0,
                owner.as_ref(),
                &Default::default(),
                0,
                1,
                None,
                &mut meter
            )
            .unwrap()
            .is_none()
    );
}
