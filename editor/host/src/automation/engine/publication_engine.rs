//! Saved-publication work and delivery in the original Automation receipt lane.
use super::*;
pub(super) use crate::publication_delivery::BuiltPublication;
use crate::publication_delivery::{self, DeliveryCheckError, DeliveryError};

pub(super) fn build(
    source: SourceLease,
    profile: crate::publication_service::PublicationProfile,
    expected: cell_project::ProjectRevision,
    output: Option<publication_delivery::NativeOutput>,
    context: cell_storage::OperationContext,
) -> Finished {
    let result = (|| {
        if expected != source.published_revision {
            return Err(BridgeError::new(
                "revision_conflict",
                "publication revision differs from original checked context",
            ));
        }
        source.check_state()?;
        pollster::block_on(publication_delivery::build_and_stage(
            source.session.as_ref(),
            expected,
            profile,
            output,
            context,
        ))
        .map_err(|error| {
            BridgeError::new(
                "publication_validation_failed",
                error.chars().take(2048).collect::<String>(),
            )
        })
    })();
    Finished::Publication { source, result }
}

fn check(
    source: &SourceLease,
    publication: &cell_publish::build::RuntimePublication,
    operation: &str,
    ctx: &HostContext<'_>,
) -> Result<(), DeliveryCheckError> {
    let checked = (|| -> Result<(), BridgeError> {
        // Busy is a deferral, never permission to drop this completed candidate.
        if ctx.busy {
            return Err(BridgeError::new(
                "busy",
                "Host has a pending local operation",
            ));
        }
        // Admission was checked before the original worker started. A close
        // barrier must still drain this admitted task; only its exact current
        // source, pending local work and current permissions gate installation.
        source.check_binding(ctx)?;
        if publication.source.project() != source.project
            || publication.source.project_revision() != source.published_revision
            || publication.source.author_cursor() != source.author_cursor
        {
            return Err(BridgeError::new(
                "revision_conflict",
                "built publication differs from the exact original checked source",
            ));
        }
        publication
            .source
            .verify_current(source.session.as_ref())
            .map_err(BridgeError::from)?;
        let project_scope = "project"
            .parse::<cell_permission::ScopePath>()
            .expect("built-in scope")
            .child(source.project.to_string())
            .expect("typed project");
        let requirements = publication
            .source
            .assets()
            .iter()
            .map(|asset| AuthorizationRequirement {
                capability: "asset.view".parse().expect("built-in capability"),
                scope: project_scope
                    .child("asset")
                    .expect("built-in scope")
                    .child(asset.to_string())
                    .expect("typed asset"),
            })
            .collect::<Vec<_>>();
        if !(ctx.authorize)(operation, &requirements) {
            return Err(BridgeError::new(
                "permission_denied",
                "publication is outside the current Host grant",
            ));
        }
        Ok(())
    })();
    checked.map_err(DeliveryCheckError::from_bridge)
}
impl Automation {
    pub(super) fn finish_publication(&mut self, mut completion: Completion, ctx: &HostContext<'_>) {
        #[cfg(any(test, feature = "test-support"))]
        if self.publication_delivery_held {
            self.publication_pending = Some(completion);
            return;
        }
        let Finished::Publication { source, result } = &mut completion.result else {
            unreachable!()
        };
        let state = match result {
            Err(error) => terminal(Err(error.clone())),
            Ok(built) => {
                let delivery = match &mut built.staged {
                    Ok(Some(staged)) => staged
                        .install(|| check(source, &built.publication, &completion.operation, ctx))
                        .map(Some),
                    Ok(None) => check(source, &built.publication, &completion.operation, ctx)
                        .map(|_| None)
                        .map_err(DeliveryError::from_check),
                    Err(error) => Err(error.clone()),
                };
                if matches!(&delivery, Err(error) if error.is_busy()) {
                    self.publication_pending = Some(completion);
                    (self.wake)();
                    return;
                }
                let mut value = publication_delivery::result_value(
                    &built.publication.report,
                    &built.publication.lints,
                    delivery,
                );
                value["context"] = serde_json::to_value(source.context(&self.instance().instance))
                    .expect("typed context");
                terminal(Ok(value))
            }
        };
        self.publication_active = None;
        self.in_flight = false;
        self.mutating = false;
        if let Some(receipt) = self.receipts.get_mut(&completion.id) {
            receipt.bytes = encode_bounded(&state, MAX_RESULT_BYTES)
                .map_or(MAX_RESULT_BYTES, |bytes| bytes.len());
            receipt.state = state;
            receipt.changed = Instant::now();
        }
    }
}
