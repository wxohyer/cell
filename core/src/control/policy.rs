use super::ControlError;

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
    pub name: String,
    pub permission: Permission,
    pub origin: PrincipalOrigin,
}

impl Principal {
    pub fn local(name: impl Into<String>, permission: Permission) -> Self {
        Self {
            name: name.into(),
            permission,
            origin: PrincipalOrigin::Local,
        }
    }

    pub fn remote(name: impl Into<String>, permission: Permission) -> Self {
        Self {
            name: name.into(),
            permission,
            origin: PrincipalOrigin::Remote,
        }
    }

    pub fn internal(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            permission: Permission::Admin,
            origin: PrincipalOrigin::Internal,
        }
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Persistence {
    #[default]
    Transient,
    User,
    Project,
}

/// Ordered from the weakest layer to the strongest layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct ControlPolicy {
    pub build_mode: BuildMode,
    pub remote_enabled: bool,
}

impl ControlPolicy {
    pub fn check(
        &self,
        principal: &Principal,
        permission: Permission,
        flags: EntryFlags,
    ) -> Result<(), ControlError> {
        if principal.permission < permission {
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
