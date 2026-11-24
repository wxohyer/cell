//! Session-facing command result reads and explicit retirement.
use super::*;
use crate::document_storage::results::{read_result, read_result_confirmation};
use crate::{ProjectCommandResult, ProjectCommandStatus};

pub(super) enum ResultObservation {
    Confirmation(ProjectDocumentResultConfirmation),
    Result(ProjectCommandResult),
}

impl FrozenMutation {
    pub(super) fn prepare_publication(
        self,
        index: &ResultIndex,
        ticket: ProjectDocumentCommandTicket,
        requirements: Vec<AuthorizationRequirement>,
        result: &ProjectCommandResult,
        created: Option<Arc<Opened>>,
    ) -> Result<Arc<Publication>> {
        self.prepare_publication_with_segments(
            index,
            ticket,
            requirements,
            result,
            created,
            Vec::new(),
        )
    }

    pub(super) fn prepare_publication_with_segments(
        mut self,
        index: &ResultIndex,
        ticket: ProjectDocumentCommandTicket,
        requirements: Vec<AuthorizationRequirement>,
        result: &ProjectCommandResult,
        created: Option<Arc<Opened>>,
        segments: Vec<DocumentSegment>,
    ) -> Result<Arc<Publication>> {
        let (result_index, root) = index.append(
            self.head.project,
            ticket.clone(),
            requirements,
            result,
            &mut self.segment,
        )?;
        self.next.result_root = Some(root);
        let plan = DocumentPublication::prepare(
            &self.head,
            self.image,
            self.next,
            ticket.command_id,
            ticket.request_binding,
            self.segment,
        )?
        .with_additional_segments(segments);
        Ok(Arc::new(Publication {
            relocating: false,
            plan,
            created,
            saving: result.status == ProjectCommandStatus::Applied,
            command: ticket.command_id,
            ticket: Some(ticket),
            result_index: Arc::new(result_index),
        }))
    }
}

impl<S: AsyncStorage> Session<S> {
    pub(super) fn make_result_ticket(
        &self,
        expected_revision: ProjectRevision,
        document: Option<(AssetId, u64)>,
        command_id: ProjectCommandId,
        command: &ProjectCommand,
    ) -> PortResult<ProjectDocumentCommandTicket> {
        let operation = "bind document command result";
        let project = self.project();
        let principal_binding = self.result_principal_binding()?;
        let binding_prefix = (
            "document-command-result/2",
            project,
            expected_revision,
            document,
            command_id,
            principal_binding,
        );
        let binding = match command {
            ProjectCommand::ImportDocumentResources { resources } => {
                let command = super::resource_import::import_request_binding(resources)
                    .map_err(|error| port(operation, error))?;
                serde_json::to_vec(&("document-command-result/import/2", binding_prefix, command))
            }
            _ => {
                let (schema, project, revision, document, id, principal) = binding_prefix;
                serde_json::to_vec(&(schema, project, revision, document, id, principal, command))
            }
        }
        .map_err(|error| port(operation, invalid(error.to_string())))?;
        if binding.len() > MAX_COMMAND_BYTES {
            return Err(port(operation, budget("document command is too large")));
        }
        Ok(ProjectDocumentCommandTicket {
            project,
            command_id,
            expected_revision,
            principal_binding,
            request_binding: BlobId::for_bytes(&binding),
        })
    }

    pub(super) async fn query_result(
        &self,
        ticket: ProjectDocumentCommandTicket,
    ) -> PortResult<ProjectDocumentCommandOutcome> {
        let _generation = self.read_generation()?;
        self.authorize_project_view()?;
        let operation = "query document command result";
        if ticket.project != self.project() {
            return Err(port(
                operation,
                invalid("command ticket belongs to another project"),
            ));
        }
        self.authorize_result_principal(&ticket)?;
        let (image, index, busy, sequence) = {
            let state = self.lock()?;
            if let Some(pending) = state
                .pending
                .as_ref()
                .and_then(|publication| publication.ticket.as_ref())
                && pending.command_id == ticket.command_id
            {
                if pending != &ticket {
                    return Err(port(
                        operation,
                        invalid("pending command result binding differs"),
                    ));
                }
                return Ok(ProjectDocumentCommandOutcome::AwaitingRecovery);
            }
            (
                state.durable_image,
                Arc::clone(&state.result_index),
                state.pending.is_some(),
                state.durable.sequence,
            )
        };
        let context = OperationContext::default();
        self.verify_image(image, &context).await?;
        let state = if let Some((sequence, slot)) = index.find(ticket.command_id) {
            if slot.binding != ticket.request_binding {
                return Err(port(
                    operation,
                    invalid("original command result binding differs"),
                ));
            }
            if slot.record.is_some() {
                let reader = Reader::new(self.publisher.storage(), self.project(), &context);
                let mut limit = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
                let result = read_result(
                    &reader,
                    sequence,
                    slot,
                    &mut limit,
                    &ticket,
                    |requirements| self.authorize_result(requirements),
                )
                .await
                .map_err(|error| port(operation, error))?;
                ProjectDocumentCommandOutcome::Synced { result }
            } else {
                ProjectDocumentCommandOutcome::Expired
            }
        } else if ticket.expected_revision.value() < index.retired_through() {
            ProjectDocumentCommandOutcome::Expired
        } else if !busy
            && self.mode == ProjectAccessMode::Writable
            && ticket.expected_revision.value() == sequence
        {
            self.writer()?;
            ProjectDocumentCommandOutcome::NotCommitted
        } else {
            ProjectDocumentCommandOutcome::Unknown
        };
        self.verify_image(image, &context).await?;
        let current = self.lock()?;
        if current.durable_image != image || current.pending.is_some() != busy {
            return Err(conflict("document result selection changed while querying"));
        }
        Ok(state)
    }

    pub(super) async fn acknowledge_result(
        &self,
        observed: ResultObservation,
    ) -> PortResult<ProjectDocumentCommandAcknowledgement> {
        let _generation = self.read_generation()?;
        self.writer()?;
        self.authorize_project_view()?;
        let operation = "acknowledge document command result";
        let (command_id, revision) = match &observed {
            ResultObservation::Confirmation(confirmation) => {
                if confirmation.ticket.project != self.project() {
                    return Err(port(
                        operation,
                        invalid("command ticket belongs to another project"),
                    ));
                }
                self.authorize_result_principal(&confirmation.ticket)?;
                (confirmation.ticket.command_id, confirmation.revision)
            }
            ResultObservation::Result(result) => (result.command_id, result.revision),
        };
        let (head, image, index) = {
            let state = self.lock()?;
            if state.pending.is_some() {
                return Err(busy());
            }
            (
                state.durable.clone(),
                state.durable_image,
                Arc::clone(&state.result_index),
            )
        };
        let context = OperationContext::default();
        self.verify_image(image, &context).await?;
        let Some((sequence, slot)) = index.find(command_id) else {
            return if revision.value() <= index.retired_through() {
                Ok(ProjectDocumentCommandAcknowledgement::Expired)
            } else {
                Err(port(
                    operation,
                    invalid("command result does not have a durable receipt"),
                ))
            };
        };
        if sequence != revision.value() {
            return Err(port(
                operation,
                invalid("document result confirmation revision differs"),
            ));
        }
        if let ResultObservation::Confirmation(confirmation) = &observed
            && confirmation.ticket.request_binding != slot.binding
        {
            return Err(port(
                operation,
                invalid("document result confirmation binding differs"),
            ));
        }
        if slot.record.is_none() {
            return Ok(ProjectDocumentCommandAcknowledgement::Expired);
        }
        let reader = Reader::new(self.publisher.storage(), self.project(), &context);
        let mut limit = DocumentStorageReadBudget::new(OPEN_BYTES, OPEN_RANGES);
        let confirmation =
            read_result_confirmation(&reader, sequence, slot, &mut limit, |requirements| {
                self.authorize_result(requirements)
            })
            .await
            .map_err(|error| port(operation, error))?;
        self.authorize_result_principal(&confirmation.ticket)?;
        let observed = match observed {
            ResultObservation::Confirmation(confirmation) => confirmation,
            ResultObservation::Result(result) => confirmation
                .ticket
                .confirmation(&result)
                .map_err(|error| port(operation, error))?,
        };
        if observed != confirmation {
            return Err(port(
                operation,
                invalid("document result confirmation differs from original"),
            ));
        }
        let command = SystemIdGenerator.generate();
        let mut segment = DocumentSegment::new(self.project(), command, 0);
        let (index, root) = index
            .acknowledge(self.project(), sequence, &confirmation.ticket, &mut segment)
            .map_err(|error| port(operation, error))?;
        let plan = DocumentPublication::prepare_acknowledgement(&head, image, root, segment)
            .map_err(|error| port(operation, error))?;
        self.verify_image(image, &context).await?;
        {
            let mut state = self.lock()?;
            if state.pending.is_some() || state.durable_image != image {
                return Err(conflict(
                    "document result selection changed before acknowledgement",
                ));
            }
            state.pending = Some(Arc::new(Publication {
                relocating: false,
                plan,
                saving: false,
                created: None,
                command,
                ticket: None,
                result_index: Arc::new(index),
            }));
        }
        self.flush().await?;
        Ok(ProjectDocumentCommandAcknowledgement::Acknowledged)
    }

    fn authorize_result(&self, requirements: &[AuthorizationRequirement]) -> Result<()> {
        for required in requirements {
            authorize(&self.metadata.policies, &self.principal, required)?;
        }
        Ok(())
    }

    fn result_principal_binding(&self) -> PortResult<BlobId> {
        let bytes = serde_json::to_vec(&self.principal)
            .map_err(|error| port("bind document result principal", invalid(error.to_string())))?;
        Ok(BlobId::for_bytes(&bytes))
    }

    pub(super) fn authorize_result_principal(
        &self,
        ticket: &ProjectDocumentCommandTicket,
    ) -> PortResult<()> {
        if ticket.principal_binding != self.result_principal_binding()? {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::PermissionDenied,
                "read document command result",
                "document result belongs to another principal",
            ));
        }
        Ok(())
    }
}
