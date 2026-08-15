mod capability;
mod decision;
mod error;
mod id;
mod policy;
mod principal;
mod scope;

pub use capability::CapabilityId;
pub use decision::{
    AuthorizationAuditEvent, AuthorizationRequest, Decision, DecisionReason, Effect,
};
pub use error::PermissionError;
pub use id::{GroupId, PolicyId, PrincipalId, RoleId};
pub use policy::{ClaimRequirement, PolicyRule, PolicySet, SubjectSelector};
pub use principal::PrincipalContext;
pub use scope::ScopePath;

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    use super::*;

    struct Fixture {
        ids: SequenceIdGenerator,
        principal: PrincipalContext,
        view: CapabilityId,
        project: ScopePath,
        asset: ScopePath,
    }

    impl Fixture {
        fn new() -> Self {
            let mut ids = SequenceIdGenerator::default();
            Self {
                principal: PrincipalContext::new(ids.generate()),
                ids,
                view: "asset.view".parse().unwrap(),
                project: "project/demo".parse().unwrap(),
                asset: "project/demo/asset/42".parse().unwrap(),
            }
        }

        fn rule(&mut self, scope: ScopePath, effect: Effect) -> PolicyRule {
            PolicyRule::new(
                self.ids.generate(),
                SubjectSelector::Principal(self.principal.principal()),
                self.view.clone(),
                scope,
                effect,
            )
        }

        fn request(&self) -> AuthorizationRequest<'_> {
            AuthorizationRequest::new(&self.principal, &self.view, &self.asset)
        }
    }

    #[test]
    fn unmatched_requests_are_denied_by_default() {
        let fixture = Fixture::new();
        let decision = PolicySet::new().authorize(fixture.request());

        assert!(!decision.is_allowed());
        assert_eq!(decision.reason(), DecisionReason::NoMatchingRule);
    }

    #[test]
    fn parent_scope_allows_descendant_resource() {
        let mut fixture = Fixture::new();
        let mut policies = PolicySet::new();
        policies
            .insert(fixture.rule(fixture.project.clone(), Effect::Allow))
            .unwrap();

        assert!(policies.authorize(fixture.request()).is_allowed());
    }

    #[test]
    fn most_specific_scope_wins_and_equal_deny_has_priority() {
        let mut fixture = Fixture::new();
        let mut policies = PolicySet::new();
        policies
            .insert(fixture.rule(fixture.project.clone(), Effect::Deny))
            .unwrap();
        policies
            .insert(fixture.rule(fixture.asset.clone(), Effect::Allow))
            .unwrap();
        assert!(policies.authorize(fixture.request()).is_allowed());

        policies
            .insert(fixture.rule(fixture.asset.clone(), Effect::Deny))
            .unwrap();
        let decision = policies.authorize(fixture.request());
        assert_eq!(decision.reason(), DecisionReason::ExplicitDeny);
    }

    #[test]
    fn role_group_and_claim_conditions_are_enforced() {
        let mut fixture = Fixture::new();
        let role: RoleId = fixture.ids.generate();
        let group: GroupId = fixture.ids.generate();
        fixture.principal = fixture
            .principal
            .clone()
            .with_role(role)
            .with_group(group)
            .with_claim("course", "rust");

        let mut policies = PolicySet::new();
        let rule = PolicyRule::new(
            fixture.ids.generate(),
            SubjectSelector::Role(role),
            fixture.view.clone(),
            fixture.project.clone(),
            Effect::Allow,
        )
        .requiring_claim(ClaimRequirement::equals("course", "rust"));
        policies.insert(rule).unwrap();
        assert!(policies.authorize(fixture.request()).is_allowed());

        let missing_claim = PrincipalContext::new(fixture.principal.principal())
            .with_role(role)
            .with_group(group);
        let decision = policies.authorize(AuthorizationRequest::new(
            &missing_claim,
            &fixture.view,
            &fixture.asset,
        ));
        assert_eq!(decision.reason(), DecisionReason::ConditionsNotMet);
    }

    #[test]
    fn policy_sets_and_audit_events_serialize_with_typed_ids() {
        let mut fixture = Fixture::new();
        let mut policies = PolicySet::new();
        policies
            .insert(fixture.rule(fixture.project.clone(), Effect::Allow))
            .unwrap();
        let request = fixture.request();
        let event =
            AuthorizationAuditEvent::from_request(request, policies.authorize(fixture.request()));
        let json = serde_json::to_string(&event).unwrap();

        assert!(json.contains("principal:"));
        assert!(json.contains("policy:"));
        assert_eq!(
            serde_json::from_str::<AuthorizationAuditEvent>(&json).unwrap(),
            event
        );
    }

    #[test]
    fn names_and_paths_reject_ambiguous_input() {
        assert!("asset.view".parse::<CapabilityId>().is_ok());
        assert!("Asset.View".parse::<CapabilityId>().is_err());
        assert!("asset".parse::<CapabilityId>().is_err());
        assert!("project/demo".parse::<ScopePath>().is_ok());
        assert!("project/../secret".parse::<ScopePath>().is_err());
        assert!("/project/demo".parse::<ScopePath>().is_err());
    }
}
