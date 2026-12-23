//! Host result delivery owns only bounded observations, never Core execution facts.
use super::*;


impl Automation {
    pub(super) fn next_tombstone_seq(&mut self) -> u64 {
        let seq = self.tombstone_seq;
        self.tombstone_seq = self.tombstone_seq.wrapping_add(1);
        seq
    }

    /// Reclaim capacity before rejecting a new operation without weakening replay safety:
    /// 1. Expire TTL-elapsed terminal receipt bodies into compact tombstones.
    /// 2. Under byte-budget pressure, retire the oldest acknowledgeable receipt body
    ///    into its <= 1 KiB tombstone summary (never pending or uncertain outcomes).
    /// 3. At MAX_TOMBSTONES, evict the oldest acknowledged tombstone (FIFO) while
    ///    preserving unacknowledged/uncertain tombstones indefinitely.
    pub(super) fn reclaim_receipt_capacity(&mut self) {
        self.expire_result_bodies();
        while self.receipts.values().map(|v| v.bytes).sum::<usize>() + MAX_RESULT_BYTES
            > MAX_RECEIPT_BYTES
        {
            let oldest_id = self
                .receipts
                .iter()
                .filter(|(_, receipt)| is_acknowledgeable(&receipt.state))
                .min_by_key(|(id, receipt)| (receipt.changed, id.as_str()))
                .map(|(id, _)| id.clone());
            let Some(id) = oldest_id else {
                break;
            };
            self.retire_result_body(&id);
        }
        while self.receipts.len() + self.tombstones.len() >= MAX_TOMBSTONES {
            if !self.evict_oldest_acknowledged_tombstone() {
                break;
            }
        }
    }

    fn evict_oldest_acknowledged_tombstone(&mut self) -> bool {
        let oldest_id = self
            .tombstones
            .iter()
            .filter(|(_, tomb)| tomb.acknowledged)
            .min_by_key(|(id, tomb)| (tomb.seq, id.as_str()))
            .map(|(id, _)| id.clone());
        let Some(id) = oldest_id else {
            return false;
        };
        self.tombstones.remove(&id);
        true
    }

    /// TTL releases only a terminal body. Unacknowledged/uncertain UUID facts stay
    /// until acknowledged or Host shutdown; a full registry applies backpressure.
    pub(super) fn expire_result_bodies(&mut self) {
        let expired: Vec<_> = self
            .receipts
            .iter()
            .filter(|(_, receipt)| {
                is_acknowledgeable(&receipt.state)
                    && receipt.changed.elapsed() >= Duration::from_secs(TOMBSTONE_TTL_SECONDS)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.retire_result_body(&id);
        }
    }

    fn retire_result_body(&mut self, operation: &str) {
        let Some(receipt) = self.receipts.remove(operation) else {
            return;
        };
        let mut summary = terminal_summary(&receipt.state);
        summary["result_body_omitted"] = json!(true);
        summary["complete_diff"] = json!(false);
        summary["retry_safe"] = json!(false);
        summary["wire_error"] = json!("result_body_unavailable");
        // terminal_summary reserves room for the fixed expiry markers.
        debug_assert!(encode_bounded(&summary, MAX_TOMBSTONE_SUMMARY_BYTES).is_ok());
        self.private_debug_receipts.remove(operation);
        self.private_editor_ui_receipts.remove(operation);
        let seq = self.next_tombstone_seq();
        self.tombstones.insert(
            operation.to_owned(),
            Tombstone {
                generation: receipt.generation,
                acknowledged: false,
                seq,
                #[cfg(test)]
                terminal_at: receipt.changed,
                summary,
            },
        );
    }



}
