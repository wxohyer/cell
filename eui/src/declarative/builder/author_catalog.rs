//! Immutable non-rendering registration environment. Store only data and
//! code-owned function pointers, never a captured factory/adapter or Widget.
use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum CodeFactory {
    Builtin(BuiltinFactory),
    Branch(BranchFactory),
    Leaf(LeafFactory),
}
impl CodeFactory {
    fn capture(build: &RegisteredFactory) -> Option<Self> {
        match build {
            RegisteredFactory::Builtin(f) => Some(Self::Builtin(*f)),
            RegisteredFactory::Branch(f) => Some(Self::Branch(*f)),
            RegisteredFactory::FixedLeaf(f) => Some(Self::Leaf(*f)),
            RegisteredFactory::Custom(_) => None,
        }
    }
    fn instantiate(self) -> RegisteredFactory {
        match self {
            Self::Builtin(f) => RegisteredFactory::Builtin(f),
            Self::Branch(f) => RegisteredFactory::Branch(f),
            Self::Leaf(f) => RegisteredFactory::FixedLeaf(f),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct FactoryCost {
    pub parser: ParserAllocation,
    pub leaf: Option<fn(u64) -> Option<AuthoringValidationUpper>>,
    pub widget_bytes: u64,
    pub pure_fields: bool,
    pub style_adapter: bool,
}

pub(super) struct CatalogEntry {
    pub descriptor: WidgetDescriptor,
    pub layout: WidgetLayoutDescriptor,
    pub author_validator: Option<AuthorValidator>,
    pub contract: WidgetAuthoringContract,
    pub cost: FactoryCost,
    full_code: Option<CodeFactory>,
    local_code: Option<CodeFactory>,
    local_fields: Option<FieldValidator>,
    binding: Option<WidgetBindingAdapter>,
    setup_bytes: Option<u64>,
}

/// A frozen authoring environment may be borrowed on any worker. Arbitrary
/// runtime factories or captured style callbacks are never transferred.
pub struct AuthoringCatalog {
    pub(super) entries: HashMap<String, CatalogEntry>,
    pub(super) images: HashMap<String, DeclarativeImageResource>,
}
impl AuthoringCatalog {
    /// Local views cannot be mutated through the callback. They support
    /// descriptor queries, preflight and scoped validation of certified nodes.
    /// Invoke runtime/full builds with the original complete registry recipe.
    pub fn with_registry<T>(self: &Arc<Self>, f: impl FnOnce(&WidgetFactoryRegistry) -> T) -> T {
        f(&WidgetFactoryRegistry {
            registrations: HashMap::new(),
            images: HashMap::new(),
            catalog: Some(Arc::clone(self)),
        })
    }
}
impl FactoryRegistration {
    pub(super) fn cost(&self) -> FactoryCost {
        FactoryCost {
            parser: self.parser_allocation,
            leaf: self.leaf_upper,
            widget_bytes: self.widget_bytes,
            pure_fields: self.local_fields.is_some(),
            style_adapter: self.style.is_some(),
        }
    }
    pub(super) fn contract(&self) -> WidgetAuthoringContract {
        WidgetAuthoringContract {
            local: self.local_build.is_some() || self.local_fields.is_some(),
            subtree_on_attribute_override: self.descriptor.child_policy != WidgetChildPolicy::None
                && !matches!(self.build, RegisteredFactory::Branch(_)),
            layout: self.layout,
            child_policy: self.descriptor.child_policy,
            widget_bytes: self.widget_bytes,
        }
    }
}
impl WidgetFactoryRegistry {
    /// Consumes the registration recipe, moving the descriptors rather than
    /// cloning them. Author-only factory reconstruction never replays an
    /// arbitrary registration or allows a replacement callback to gain credit.
    pub fn into_authoring_catalog(self) -> AuthoringCatalog {
        let mut entries = HashMap::with_capacity(self.registrations.len());
        for (key, entry) in self.registrations {
            let cost = entry.cost();
            let contract = entry.contract();
            let setup_bytes = match &entry.style {
                Some(style) => style.registration_allocation(),
                None => Some(0),
            };
            let full_code = CodeFactory::capture(&entry.build);
            let local_code = entry.local_build.as_ref().and_then(CodeFactory::capture);
            entries.insert(
                key,
                CatalogEntry {
                    descriptor: entry.descriptor,
                    layout: entry.layout,
                    author_validator: entry.author_validator,
                    cost,
                    contract,
                    full_code,
                    local_code,
                    local_fields: entry.local_fields,
                    binding: entry.binding,
                    setup_bytes,
                },
            );
        }
        AuthoringCatalog {
            entries,
            images: self.images,
        }
    }

    pub(super) fn catalog_entry(&self, tag: &str) -> Option<&CatalogEntry> {
        self.catalog.as_ref()?.entries.get(tag)
    }

    pub(super) fn local_registration(&self, tag: &str) -> Option<Cow<'_, FactoryRegistration>> {
        if let Some(entry) = self.registrations.get(tag) {
            return Some(Cow::Borrowed(entry));
        }
        let e = self.catalog_entry(tag)?;
        if !e.contract.local {
            return None;
        }
        Some(Cow::Owned(FactoryRegistration {
            build: e.full_code?.instantiate(),
            local_build: e.local_code.map(CodeFactory::instantiate),
            local_fields: e.local_fields,
            widget_bytes: e.cost.widget_bytes,
            parser_allocation: e.cost.parser,
            leaf_upper: e.cost.leaf,
            descriptor: e.descriptor.clone(),
            binding: e.binding,
            style: if e.descriptor.builtin {
                styles::adapter(tag)
            } else {
                None
            },
            layout: e.layout,
            author_validator: e.author_validator,
        }))
    }

    pub(super) fn factory_cost(&self, tag: &str) -> Option<FactoryCost> {
        self.registrations
            .get(tag)
            .map(FactoryRegistration::cost)
            .or_else(|| self.catalog_entry(tag).map(|e| e.cost))
    }

    /// Include the cost of reconstructing this tag on a catalog-view worker.
    /// The bound remains valid when the quote and execution use different views.
    pub(super) fn local_setup_bytes(&self, tag: &str) -> Option<u64> {
        match self.catalog_entry(tag) {
            Some(e) => self
                .descriptor_clone_allocation(tag)?
                .checked_add(e.setup_bytes?),
            None => {
                let entry = self.registrations.get(tag)?;
                let adapter = match &entry.style {
                    Some(style) => style.registration_allocation()?,
                    None => 0,
                };
                self.descriptor_clone_allocation(tag)?.checked_add(adapter)
            }
        }
    }
}

impl CatalogEntry {
    pub(super) fn full_code_is_builtin(&self) -> bool {
        matches!(
            self.full_code,
            Some(CodeFactory::Builtin(_) | CodeFactory::Branch(_))
        )
    }
}
