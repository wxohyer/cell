//! pending fixture子模块：ResultsIndex的CID顺序与作者History顺序是两种独立合同。
use super::*;
use crate::reference_format as refs;

#[test]
fn cold_receipts_follow_results_index_cid_order_while_history_keeps_acceptance_order() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        // 非nil且带UUID variant/version的合法ProjectCommandId；明确逆序接受。
        let high: ProjectCommandId = "projectcmd:00000000-0000-4000-8000-000000000020"
            .parse()
            .unwrap();
        let low: ProjectCommandId = "projectcmd:00000000-0000-4000-8000-000000000010"
            .parse()
            .unwrap();
        assert!(low < high);
        assert!(low.to_string() < high.to_string());
        let mut first = f.request(f.a, 1).await;
        first.command.command_id = high;
        let first_result = f.accept(&first).await;
        let mut second = f.request(f.a, 2).await;
        second.command.command_id = low;
        let second_result = f.accept(&second).await;
        assert_eq!(first_result.command_id, high);
        assert_eq!(second_result.command_id, low);
        assert_eq!(
            f.session
                .edit_receipt_order
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![high, low]
        );
        let (undo, redo) = f.session.history.entries_for_backup();
        assert!(redo.is_empty());
        assert_eq!(undo.len(), 2);
        let entry_ids = undo.iter().map(|entry| entry.id).collect::<Vec<_>>();
        f.session.flush_recovery().await.unwrap();
        let cold = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            cold.edit_receipt_order.iter().copied().collect::<Vec<_>>(),
            vec![low, high],
            "cold receipt retirement order follows the complete ResultsIndex CID order, not WAL arrival order"
        );
        assert_eq!(cold.reference_cached_edit(&first), Some(first_result));
        assert_eq!(
            cold.reference_cached_edit(&second),
            Some(second_result.clone())
        );
        assert_eq!(cold.edit_cursor(), second_result.to);
        let body = cold.read_domain_document(&f.principal, f.a).await.unwrap();
        assert_eq!(
            Body::checked(body.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            2
        );
        let (undo, redo) = cold.history.entries_for_backup();
        assert!(redo.is_empty());
        assert_eq!(
            undo.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            entry_ids
        );
        let mut creators = Vec::new();
        for entry in undo {
            let stored = entry.reference_entry().unwrap();
            let request: refs::RequestData = refs::read_mixed(
                &cold.storage,
                &refs::ObjectBatch::default(),
                &stored.request,
                cold.state.catalog.project_id,
                refs::Role::Request,
                &mut refs::Budget::cold(),
            )
            .await
            .unwrap();
            let refs::RequestData::Author { value } = request else {
                panic!("history creator must remain the original author request")
            };
            creators.push(value.command.command_id);
            match value.command.command_id {
                id if id == high => assert_eq!(value, first),
                id if id == low => assert_eq!(value, second),
                other => panic!("unexpected history creator {other}"),
            }
        }
        assert_eq!(creators, vec![high, low]);
        let untouched = cold.read_domain_document(&f.principal, f.b).await.unwrap();
        assert_eq!(
            untouched.bytes.materialize(MAX as usize).unwrap(),
            f.original_b.as_slice()
        );
    });
}
