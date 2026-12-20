//! Host result delivery owns only bounded observations, never Core execution facts.
use super::*;


impl Automation {
    /// TTL releases only a terminal body. The reserved UUID fact stays until this
    /// Host startup ends; a full registry applies admission backpressure.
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
        self.tombstones.insert(
            operation.to_owned(),
            Tombstone {
                generation: receipt.generation,
                acknowledged: false,
                #[cfg(test)]
                terminal_at: receipt.changed,
                summary,
            },
        );
    }



}
