use serde::{Deserialize, Serialize};

use crate::{CapabilityId, PolicyId, PrincipalId, ScopePath};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    Allow,
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecisionReason {
    Allowed,
    ExplicitDeny,
    ConditionsNotMet,
    NoMatchingRule,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    effect: Effect,
    reason: DecisionReason,
    matched_policy: Option<PolicyId>,
}

impl Decision {
    pub(crate) fn allowed(policy: PolicyId) -> Self {
        Self {
            effect: Effect::Allow,
            reason: DecisionReason::Allowed,
            matched_policy: Some(policy),
        }
    }

    pub(crate) fn denied(reason: DecisionReason, policy: Option<PolicyId>) -> Self {
        Self {
            effect: Effect::Deny,
            reason,
            matched_policy: policy,
        }
    }

    pub fn is_allowed(&self) -> bool {
        self.effect == Effect::Allow
    }

    pub fn effect(&self) -> Effect {
        self.effect
    }

    pub fn reason(&self) -> DecisionReason {
        self.reason
    }

    pub fn matched_policy(&self) -> Option<PolicyId> {
        self.matched_policy
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AuthorizationRequest<'a> {
    pub principal: &'a crate::PrincipalContext,
    pub capability: &'a CapabilityId,
    pub scope: &'a ScopePath,
}

impl<'a> AuthorizationRequest<'a> {
    pub fn new(
        principal: &'a crate::PrincipalContext,
        capability: &'a CapabilityId,
        scope: &'a ScopePath,
    ) -> Self {
        Self {
            principal,
            capability,
            scope,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationAuditEvent {
    pub principal: PrincipalId,
    pub capability: CapabilityId,
    pub scope: ScopePath,
    pub decision: Decision,
}

impl AuthorizationAuditEvent {
    pub fn from_request(request: AuthorizationRequest<'_>, decision: Decision) -> Self {
        Self {
            principal: request.principal.principal(),
            capability: request.capability.clone(),
            scope: request.scope.clone(),
            decision,
        }
    }
}
