//! Per-owning-root declaration members and exact-name indexes; no codec.
use super::*;

pub(super) trait NamedDeclaration: Clone + PartialEq + Serialize {
    type Id: Copy + Ord;
    fn id(&self) -> Self::Id;
    fn declaration_name(&self) -> &String;
}
impl NamedDeclaration for VariableDeclaration {
    type Id = VariableId;
    fn id(&self) -> VariableId {
        self.id
    }
    fn declaration_name(&self) -> &String {
        &self.name
    }
}
impl NamedDeclaration for InterfaceDeclaration {
    type Id = blueprint_definition::ExportId;
    fn id(&self) -> Self::Id {
        self.id
    }
    fn declaration_name(&self) -> &String {
        &self.name
    }
}
pub(super) struct DeclarationMembers<V: NamedDeclaration> {
    pub(super) values: ordered_members::OrderedMembers<V::Id, V>,
    names: PersistentAuthorMap<Arc<str>, V::Id>,
}
impl<V: NamedDeclaration> Clone for DeclarationMembers<V> {
    fn clone(&self) -> Self {
        Self {
            values: self.values.clone(),
            names: self.names.clone(),
        }
    }
}
impl<V: NamedDeclaration> DeclarationMembers<V> {
    pub(super) fn from_values(values: &[V]) -> Result<Self, ProjectCommandError> {
        let mut result = Self {
            values: Default::default(),
            names: Default::default(),
        };
        for value in values {
            let spelling = value.declaration_name();
            if spelling.trim().is_empty()
                || spelling.len() > 1024
                || result
                    .names
                    .get_key_value_borrowed(spelling.as_str())
                    .is_some()
            {
                return Err(invalid("empty, oversized or duplicate declaration name"));
            }
            result.values = result
                .values
                .append_new(
                    value.id(),
                    Arc::new(value.clone()),
                    MemberBudget::UNRESTRICTED,
                )
                .map_err(|_| invalid("invalid declaration identity/order"))?
                .0;
            result.names = result
                .names
                .inserted(Arc::from(spelling.as_str()), value.id())
                .0;
        }
        Ok(result)
    }
    pub(super) fn get(&self, id: &V::Id) -> Option<&V> {
        self.values.get(id)
    }
    pub(super) fn len(&self) -> usize {
        self.values.len()
    }
    pub(super) fn iter(&self) -> impl Clone + ExactSizeIterator<Item = &V> {
        self.values.iter().map(|(_, value)| value)
    }
    pub(super) fn change_membership(
        &self,
        id: V::Id,
        before: Option<&V>,
        after: Option<&V>,
        previous: Option<V::Id>,
        next: Option<V::Id>,
    ) -> Result<Self, ProjectCommandError> {
        if before.is_some()
            && (self.values.previous(&id) != Some(&previous)
                || self.values.next(&id) != Some(&next))
        {
            return Err(invalid("current declaration order differs"));
        }
        match (before, after) {
            (Some(a), Some(b)) => self.replace_exact(&id, a, b.clone()).map(|v| v.0),
            (None, Some(value)) => {
                if let Some(known) = self.values.known(&id)
                    && !exact_json_eq(known.as_ref(), value)
                {
                    return Err(invalid(
                        "restored declaration differs from exact retired source",
                    ));
                }
                let spelling = value.declaration_name();
                if value.id() != id
                    || spelling.trim().is_empty()
                    || spelling.len() > 1024
                    || self
                        .names
                        .get_key_value_borrowed(spelling.as_str())
                        .is_some()
                {
                    return Err(invalid(
                        "declaration identity/name conflicts with current source",
                    ));
                }
                let (values, _) = self
                    .values
                    .insert_between(
                        id,
                        Arc::new(value.clone()),
                        previous,
                        next,
                        MemberBudget::UNRESTRICTED,
                    )
                    .map_err(|_| invalid("cannot insert current declaration at anchors"))?;
                Ok(Self {
                    values,
                    names: self.names.inserted(Arc::from(spelling.as_str()), id).0,
                })
            }
            (Some(value), None) => {
                if value.id() != id
                    || self
                        .names
                        .get_key_value_borrowed(value.declaration_name().as_str())
                        .map(|(_, v)| v)
                        != Some(&id)
                {
                    return Err(invalid(
                        "declaration identity/name differs from current source",
                    ));
                }
                let (values, _) = self
                    .values
                    .retire_exact(&id, value, MemberBudget::UNRESTRICTED)
                    .map_err(|_| invalid("cannot retire exact declaration"))?;
                Ok(Self {
                    values,
                    names: self
                        .names
                        .removed(
                            self.names
                                .get_key_value_borrowed(value.declaration_name().as_str())
                                .expect("checked name")
                                .0,
                        )
                        .0,
                })
            }
            _ => Err(invalid("empty declaration change")),
        }
    }
    pub(super) fn replace_exact(
        &self,
        id: &V::Id,
        expected: &V,
        replacement: V,
    ) -> Result<(Self, CollectionEditStats), ProjectCommandError> {
        let old = self
            .values
            .get(id)
            .ok_or_else(|| invalid("declaration identity missing"))?;
        if old != expected || replacement.id() != *id {
            return Err(invalid("declaration exact old value or identity differs"));
        }
        let before = old.declaration_name();
        let after = replacement.declaration_name();
        if after.trim().is_empty() || after.len() > 1024 {
            return Err(invalid("invalid declaration name"));
        }
        // Exact original spelling is the key. trim is an empty-name test only.
        if self
            .names
            .get_key_value_borrowed(before.as_str())
            .map(|(_, v)| v)
            != Some(id)
        {
            return Err(invalid("declaration name index differs from current root"));
        }
        if self
            .names
            .get_key_value_borrowed(after.as_str())
            .is_some_and(|(_, other)| other != id)
        {
            return Err(invalid(
                "declaration name is already used in this namespace",
            ));
        }
        let mut names = self.names.clone();
        let mut work = CollectionEditStats::default();
        if before != after {
            let (next, a) = names.removed(
                self.names
                    .get_key_value_borrowed(before.as_str())
                    .expect("checked name")
                    .0,
            );
            names = next;
            let (next, b) = names.inserted(Arc::from(after.as_str()), *id);
            names = next;
            work = a
                .checked_add(b)
                .map_err(|_| invalid("collection work count overflow"))?;
        }
        let (values, edit) = self
            .values
            .replace_exact(
                id,
                expected,
                Arc::new(replacement),
                MemberBudget::UNRESTRICTED,
            )
            .map_err(|_| invalid("declaration identity/value changed during transition"))?;
        work = work
            .checked_add(edit)
            .map_err(|_| invalid("collection work count overflow"))?;
        Ok((Self { values, names }, work))
    }
}
#[derive(Clone, Copy)]
pub(super) enum DeclarationTarget {
    Variable(DefinitionId, VariableId),
    Interface(DefinitionId, blueprint_definition::ExportId),
}
pub(super) fn declaration_target(
    asset: AssetId,
    reference: &SemanticRef,
) -> Result<DeclarationTarget, ProjectCommandError> {
    let cell_semantics::SemanticIdentity::DocumentPath { document, path } = &reference.identity
    else {
        return Err(invalid("complete declaration document path required"));
    };
    if *document != asset.into_raw() {
        return Err(invalid("declaration owner differs"));
    }
    let mut parts = path.as_str().split('/');
    if parts.next() != Some("behavior") {
        return Err(invalid("declaration path namespace differs"));
    }
    let definition = parts
        .next()
        .and_then(|s| s.parse::<DefinitionId>().ok())
        .ok_or_else(|| invalid("declaration definition identity missing"))?;
    let kind = parts
        .next()
        .ok_or_else(|| invalid("declaration kind missing"))?;
    let text = parts
        .next()
        .ok_or_else(|| invalid("declaration identity missing"))?;
    if parts.next().is_some() {
        return Err(invalid("declaration path has unexpected suffix"));
    }
    match kind {
        "variables" => {
            let id = text
                .parse::<VariableId>()
                .map_err(|_| invalid("invalid variable identity"))?;
            if behavior::member_ref(*document, definition, kind, id) != *reference {
                return Err(invalid("variable Ref kind/scope differs"));
            }
            Ok(DeclarationTarget::Variable(definition, id))
        }
        "interfaces" => {
            let id = text
                .parse::<blueprint_definition::ExportId>()
                .map_err(|_| invalid("invalid interface identity"))?;
            if behavior::member_ref(*document, definition, kind, id) != *reference {
                return Err(invalid("interface Ref kind/scope differs"));
            }
            Ok(DeclarationTarget::Interface(definition, id))
        }
        _ => Err(invalid("unsupported declaration kind")),
    }
}
