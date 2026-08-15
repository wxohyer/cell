use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{GroupId, PrincipalId, RoleId};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrincipalContext {
    principal: PrincipalId,
    #[serde(default)]
    roles: BTreeSet<RoleId>,
    #[serde(default)]
    groups: BTreeSet<GroupId>,
    #[serde(default)]
    claims: BTreeMap<String, String>,
}

impl PrincipalContext {
    pub fn new(principal: PrincipalId) -> Self {
        Self {
            principal,
            roles: BTreeSet::new(),
            groups: BTreeSet::new(),
            claims: BTreeMap::new(),
        }
    }

    pub fn principal(&self) -> PrincipalId {
        self.principal
    }

    pub fn roles(&self) -> impl Iterator<Item = RoleId> + '_ {
        self.roles.iter().copied()
    }

    pub fn groups(&self) -> impl Iterator<Item = GroupId> + '_ {
        self.groups.iter().copied()
    }

    pub fn claim(&self, key: &str) -> Option<&str> {
        self.claims.get(key).map(String::as_str)
    }

    pub fn with_role(mut self, role: RoleId) -> Self {
        self.roles.insert(role);
        self
    }

    pub fn with_group(mut self, group: GroupId) -> Self {
        self.groups.insert(group);
        self
    }

    pub fn with_claim(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.claims.insert(key.into(), value.into());
        self
    }

    pub(crate) fn has_role(&self, role: RoleId) -> bool {
        self.roles.contains(&role)
    }

    pub(crate) fn has_group(&self, group: GroupId) -> bool {
        self.groups.contains(&group)
    }
}
