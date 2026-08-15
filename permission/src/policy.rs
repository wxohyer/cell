use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    AuthorizationRequest, CapabilityId, Decision, DecisionReason, Effect, GroupId, PermissionError,
    PolicyId, PrincipalContext, PrincipalId, RoleId, ScopePath,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubjectSelector {
    Anyone,
    Principal(PrincipalId),
    Role(RoleId),
    Group(GroupId),
}

impl SubjectSelector {
    fn matches(&self, principal: &PrincipalContext) -> bool {
        match self {
            Self::Anyone => true,
            Self::Principal(id) => *id == principal.principal(),
            Self::Role(id) => principal.has_role(*id),
            Self::Group(id) => principal.has_group(*id),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimRequirement {
    pub key: String,
    pub value: String,
}

impl ClaimRequirement {
    pub fn equals(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
        }
    }

    fn matches(&self, principal: &PrincipalContext) -> bool {
        principal.claim(&self.key) == Some(self.value.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRule {
    pub id: PolicyId,
    pub subject: SubjectSelector,
    pub capability: CapabilityId,
    pub scope: ScopePath,
    pub effect: Effect,
    #[serde(default)]
    pub conditions: Vec<ClaimRequirement>,
}

impl PolicyRule {
    pub fn new(
        id: PolicyId,
        subject: SubjectSelector,
        capability: CapabilityId,
        scope: ScopePath,
        effect: Effect,
    ) -> Self {
        Self {
            id,
            subject,
            capability,
            scope,
            effect,
            conditions: Vec::new(),
        }
    }

    pub fn requiring_claim(mut self, requirement: ClaimRequirement) -> Self {
        self.conditions.push(requirement);
        self
    }

    fn conditions_match(&self, principal: &PrincipalContext) -> bool {
        self.conditions
            .iter()
            .all(|condition| condition.matches(principal))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicySet {
    rules: BTreeMap<PolicyId, PolicyRule>,
}

impl PolicySet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, rule: PolicyRule) -> Result<(), PermissionError> {
        if self.rules.contains_key(&rule.id) {
            return Err(PermissionError::DuplicatePolicy(rule.id.to_string()));
        }
        self.rules.insert(rule.id, rule);
        Ok(())
    }

    pub fn remove(&mut self, id: PolicyId) -> Option<PolicyRule> {
        self.rules.remove(&id)
    }

    pub fn rules(&self) -> impl Iterator<Item = &PolicyRule> {
        self.rules.values()
    }

    pub fn authorize(&self, request: AuthorizationRequest<'_>) -> Decision {
        let mut condition_failed = false;
        let mut candidates = self
            .rules
            .values()
            .filter(|rule| {
                rule.subject.matches(request.principal)
                    && rule.capability == *request.capability
                    && rule.scope.is_ancestor_of(request.scope)
            })
            .filter(|rule| {
                let matches = rule.conditions_match(request.principal);
                condition_failed |= !matches;
                matches
            })
            .collect::<Vec<_>>();

        let Some(max_depth) = candidates.iter().map(|rule| rule.scope.depth()).max() else {
            return if condition_failed {
                Decision::denied(DecisionReason::ConditionsNotMet, None)
            } else {
                Decision::denied(DecisionReason::NoMatchingRule, None)
            };
        };

        candidates.retain(|rule| rule.scope.depth() == max_depth);
        if let Some(rule) = candidates.iter().find(|rule| rule.effect == Effect::Deny) {
            return Decision::denied(DecisionReason::ExplicitDeny, Some(rule.id));
        }

        let rule = candidates
            .into_iter()
            .min_by_key(|rule| rule.id)
            .expect("a maximum scope depth requires at least one candidate");
        Decision::allowed(rule.id)
    }
}
