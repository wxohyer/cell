use cell_id::{CellId, NamespacedIdGenerator};
use cell_permission::{
    AuthorizationRequest, CapabilityId, Effect, PolicyId, PolicyRule, PolicySet, PrincipalContext,
    PrincipalId, RoleId, ScopePath, SubjectSelector,
};
use serde::{Deserialize, Serialize};

use super::ControlError;

const CONTROL_ID_NAMESPACE: [u8; 16] = *b"CellControlIdsV1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildMode {
    #[default]
    Development,
    Profile,
    Release,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Permission {
    #[default]
    Read,
    Operate,
    Admin,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrincipalOrigin {
    #[default]
    Local,
    Remote,
    Internal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub id: PrincipalId,
    pub name: String,
    pub permission: Permission,
    pub origin: PrincipalOrigin,
}

impl Principal {
    pub fn local(name: impl Into<String>, permission: Permission) -> Self {
        let name = name.into();
        Self {
            id: principal_id(PrincipalOrigin::Local, &name),
            name,
            permission,
            origin: PrincipalOrigin::Local,
        }
    }

    pub fn remote(name: impl Into<String>, permission: Permission) -> Self {
        let name = name.into();
        Self {
            id: principal_id(PrincipalOrigin::Remote, &name),
            name,
            permission,
            origin: PrincipalOrigin::Remote,
        }
    }

    pub fn internal(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: principal_id(PrincipalOrigin::Internal, &name),
            name,
            permission: Permission::Admin,
            origin: PrincipalOrigin::Internal,
        }
    }

    pub fn with_id(mut self, id: PrincipalId) -> Self {
        self.id = id;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EntryFlags {
    pub read_only: bool,
    pub sensitive: bool,
    pub developer_only: bool,
    pub remote_allowed: bool,
    pub requires_restart: bool,
}

impl EntryFlags {
    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    pub fn sensitive(mut self) -> Self {
        self.sensitive = true;
        self
    }

    pub fn developer_only(mut self) -> Self {
        self.developer_only = true;
        self
    }

    pub fn allow_remote(mut self) -> Self {
        self.remote_allowed = true;
        self
    }

    pub fn requires_restart(mut self) -> Self {
        self.requires_restart = true;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Persistence {
    #[default]
    Transient,
    User,
    Project,
}

impl Persistence {
    pub fn value_source(self) -> Option<ValueSource> {
        match self {
            Self::Transient => None,
            Self::User => Some(ValueSource::User),
            Self::Project => Some(ValueSource::Project),
        }
    }
}

/// Ordered from the weakest layer to the strongest layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ValueSource {
    #[default]
    Default,
    Project,
    Platform,
    User,
    CommandLine,
    Session,
    CodeOverride,
}

pub(crate) struct ControlAuthorizer {
    policies: PolicySet,
    read_role: RoleId,
    operate_role: RoleId,
    admin_role: RoleId,
    read_capability: CapabilityId,
    operate_capability: CapabilityId,
    admin_capability: CapabilityId,
    scope: ScopePath,
}

impl ControlAuthorizer {
    pub fn new() -> Self {
        let ids = control_ids();
        let read_role = ids.derive("role:read");
        let operate_role = ids.derive("role:operate");
        let admin_role = ids.derive("role:admin");
        let read_capability: CapabilityId = "control.level.read".parse().expect("valid capability");
        let operate_capability: CapabilityId =
            "control.level.operate".parse().expect("valid capability");
        let admin_capability: CapabilityId =
            "control.level.admin".parse().expect("valid capability");
        let scope: ScopePath = "control".parse().expect("valid control scope");
        let mut policies = PolicySet::new();

        for (name, role, capability) in [
            ("policy:read", read_role, read_capability.clone()),
            ("policy:operate", operate_role, operate_capability.clone()),
            ("policy:admin", admin_role, admin_capability.clone()),
        ] {
            policies
                .insert(PolicyRule::new(
                    ids.derive::<PolicyId>(name),
                    SubjectSelector::Role(role),
                    capability,
                    scope.clone(),
                    Effect::Allow,
                ))
                .expect("legacy control policy IDs are unique");
        }

        Self {
            policies,
            read_role,
            operate_role,
            admin_role,
            read_capability,
            operate_capability,
            admin_capability,
            scope,
        }
    }

    fn authorize(&self, principal: &Principal, permission: Permission) -> bool {
        let mut context = PrincipalContext::new(principal.id).with_role(self.read_role);
        if principal.permission >= Permission::Operate {
            context = context.with_role(self.operate_role);
        }
        if principal.permission >= Permission::Admin {
            context = context.with_role(self.admin_role);
        }
        let capability = match permission {
            Permission::Read => &self.read_capability,
            Permission::Operate => &self.operate_capability,
            Permission::Admin => &self.admin_capability,
        };
        self.policies
            .authorize(AuthorizationRequest::new(&context, capability, &self.scope))
            .is_allowed()
    }
}

impl Default for ControlAuthorizer {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ControlPolicy<'a> {
    pub build_mode: BuildMode,
    pub remote_enabled: bool,
    pub authorizer: &'a ControlAuthorizer,
}

impl ControlPolicy<'_> {
    pub fn check(
        &self,
        principal: &Principal,
        permission: Permission,
        flags: EntryFlags,
    ) -> Result<(), ControlError> {
        if !self.authorizer.authorize(principal, permission) {
            return Err(ControlError::PermissionDenied(format!(
                "{} requires {permission:?} permission",
                principal.name
            )));
        }
        if flags.developer_only && self.build_mode == BuildMode::Release {
            return Err(ControlError::Unavailable(
                "developer-only control is unavailable in release builds".to_owned(),
            ));
        }
        if principal.origin == PrincipalOrigin::Remote {
            if !self.remote_enabled {
                return Err(ControlError::Unavailable(
                    "remote control is disabled".to_owned(),
                ));
            }
            if !flags.remote_allowed {
                return Err(ControlError::PermissionDenied(
                    "this control is not available remotely".to_owned(),
                ));
            }
        }
        Ok(())
    }
}

fn control_ids() -> NamespacedIdGenerator {
    NamespacedIdGenerator::new(
        CellId::from_bytes(CONTROL_ID_NAMESPACE).expect("control ID namespace is non-nil"),
    )
}

fn principal_id(origin: PrincipalOrigin, name: &str) -> PrincipalId {
    control_ids().derive(format!("principal:{origin:?}:{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn principal_ids_are_stable_and_origin_scoped() {
        let local = Principal::local("teacher", Permission::Admin);
        let same = Principal::local("teacher", Permission::Read);
        let remote = Principal::remote("teacher", Permission::Admin);

        assert_eq!(local.id, same.id);
        assert_ne!(local.id, remote.id);
        assert!(local.id.to_string().starts_with("principal:"));
    }

    #[test]
    fn legacy_levels_are_evaluated_by_shared_policy_set() {
        let authorizer = ControlAuthorizer::new();
        let reader = Principal::local("reader", Permission::Read);
        let operator = Principal::local("operator", Permission::Operate);
        let admin = Principal::local("admin", Permission::Admin);

        assert!(authorizer.authorize(&reader, Permission::Read));
        assert!(!authorizer.authorize(&reader, Permission::Operate));
        assert!(authorizer.authorize(&operator, Permission::Operate));
        assert!(!authorizer.authorize(&operator, Permission::Admin));
        assert!(authorizer.authorize(&admin, Permission::Admin));
    }
}
