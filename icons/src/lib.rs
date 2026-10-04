//! Platform-independent icon packages, validated sources and bounded raster preparation.
mod key;
mod raster;
mod registry;
pub use key::{IconKey, IconRef, IconSize};
pub use registry::{IconRegistry, IconStats, RasterKey, RasterizedIcon, RegistryLimits};

use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

#[cfg(feature = "builtin")]
pub mod app;
#[cfg(feature = "builtin")]
pub mod builtin;
#[cfg(feature = "test-fixtures")]
pub mod fixtures;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IconError {
    #[error("invalid icon key: {0}")]
    InvalidKey(String),
    #[error("duplicate icon or package: {0}")]
    Duplicate(String),
    #[error("missing icon: {0}")]
    Missing(String),
    #[error("invalid icon resource: {0}")]
    Invalid(String),
    #[error("unsupported SVG feature: {0}")]
    Unsupported(String),
    #[error("icon resource budget exceeded: {0}")]
    Budget(String),
    #[error("icon package revision changed")]
    StaleRevision,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    Symbolic,
    Original,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Svg,
    Png,
}

#[derive(Clone, Debug)]
pub struct IconSource {
    pub kind: SourceKind,
    pub path: String,
    pub bytes: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub struct IconVariant {
    pub logical_size: u16,
    pub source: IconSource,
}

#[derive(Clone, Debug)]
pub struct IconDescriptor {
    pub key: IconRef,
    pub category: String,
    pub tags: Vec<String>,
    pub description: String,
    pub license: String,
    pub default_size: u16,
    pub color_mode: ColorMode,
    pub expected_view_box: Option<[f32; 4]>,
    pub source: IconSource,
    /// SVG optical variants or PNG density alternatives, sharing one semantic identity.
    pub variants: Vec<IconVariant>,
}

#[derive(Clone, Debug)]
pub struct IconPack {
    pub namespace: String,
    pub icons: Vec<IconDescriptor>,
    pub aliases: Vec<(IconRef, IconRef)>,
}

impl IconPack {
    /// Resolve bytes through the caller's package loader. No filesystem or network I/O.
    /// Structure is checked before loading; each path is resolved once. Loading is
    /// bounded to 1 MiB per source and 16 MiB of distinct source bytes per manifest.
    /// Callers should also bound their resolver's own I/O buffers before returning.
    pub fn from_manifest(
        json: &str,
        mut resolve: impl FnMut(&str) -> Result<Arc<[u8]>, IconError>,
    ) -> Result<Self, IconError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Source {
            kind: SourceKind,
            path: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Variant {
            logical_size: u16,
            source: Source,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Entry {
            name: String,
            category: String,
            tags: Vec<String>,
            description: String,
            license: String,
            default_size: u16,
            color_mode: ColorMode,
            expected_view_box: Option<[f32; 4]>,
            source: Source,
            #[serde(default)]
            variants: Vec<Variant>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Manifest {
            format_generation: String,
            schema_id: String,
            schema_version: u32,
            namespace: String,
            icons: Vec<Entry>,
            #[serde(default, deserialize_with = "unique_aliases")]
            aliases: BTreeMap<String, String>,
        }
        if json.len() > 1024 * 1024 {
            return Err(IconError::Budget("manifest bytes".into()));
        }
        let m: Manifest =
            serde_json::from_str(json).map_err(|e| IconError::Invalid(e.to_string()))?;
        if m.format_generation != "cell-baseline-1"
            || m.schema_id != "cell.icon_pack"
            || m.schema_version != 1
        {
            return Err(IconError::Invalid("manifest version".into()));
        }
        if m.namespace.contains('/') {
            return Err(IconError::Invalid("package namespace".into()));
        }
        IconRef::parse(format!("{}/check", m.namespace))?;
        if m.icons.len().saturating_add(m.aliases.len()) > 4096 {
            return Err(IconError::Budget("manifest icon/alias count".into()));
        }
        // Validate all declarative metadata before invoking potentially expensive
        // resolver I/O. A malformed final entry must not load any earlier sources.
        let mut names = HashSet::new();
        let mut source_kinds = HashMap::new();
        let mut check_source = |source: &Source| -> Result<(), IconError> {
            validate_package_path(&source.path)?;
            if source_kinds
                .insert(source.path.clone(), source.kind)
                .is_some_and(|kind| kind != source.kind)
            {
                return Err(IconError::Invalid(format!(
                    "conflicting source kinds: {}",
                    source.path
                )));
            }
            Ok(())
        };
        for entry in &m.icons {
            IconRef::parse(format!("{}/{}", m.namespace, entry.name))?;
            if !names.insert(entry.name.as_str()) {
                return Err(IconError::Duplicate(entry.name.clone()));
            }
            if entry.default_size == 0
                || entry.default_size > 512
                || entry.license.trim().is_empty()
                || entry.category.trim().is_empty()
            {
                return Err(IconError::Invalid(format!("descriptor {}", entry.name)));
            }
            if let Some(v) = entry.expected_view_box {
                if entry.source.kind != SourceKind::Svg
                    || v.iter().any(|n| !n.is_finite())
                    || v[2] <= 0.0
                    || v[3] <= 0.0
                {
                    return Err(IconError::Invalid(format!(
                        "expected viewBox: {}",
                        entry.name
                    )));
                }
            }
            check_source(&entry.source)?;
            if entry.variants.len() > 512 {
                return Err(IconError::Budget("manifest variants".into()));
            }
            let mut sizes = HashSet::new();
            for variant in &entry.variants {
                if variant.logical_size == 0
                    || variant.logical_size > 512
                    || !sizes.insert(variant.logical_size)
                    || variant.source.kind != entry.source.kind
                {
                    return Err(IconError::Invalid(format!("variant: {}", entry.name)));
                }
                check_source(&variant.source)?;
            }
        }
        for (alias, target) in &m.aliases {
            IconRef::parse(format!("{}/{}", m.namespace, alias))?;
            IconRef::parse(format!("{}/{}", m.namespace, target))?;
            if names.contains(alias.as_str()) {
                return Err(IconError::Duplicate(alias.clone()));
            }
            let mut key = alias;
            let mut visited = HashSet::new();
            while let Some(next) = m.aliases.get(key) {
                if !visited.insert(key) || visited.len() > 16 {
                    return Err(IconError::Invalid("alias cycle/depth".into()));
                }
                key = next;
            }
            if !names.contains(key.as_str()) {
                return Err(IconError::Missing(key.clone()));
            }
        }
        let mut loaded: HashMap<String, Arc<[u8]>> = HashMap::new();
        let mut loaded_bytes = 0usize;
        let mut source = |s: Source| -> Result<IconSource, IconError> {
            let bytes = if let Some(bytes) = loaded.get(&s.path) {
                bytes.clone()
            } else {
                if loaded_bytes == 16 * 1024 * 1024 {
                    return Err(IconError::Budget("manifest loaded source bytes".into()));
                }
                let bytes = resolve(&s.path)?;
                if bytes.is_empty() {
                    return Err(IconError::Invalid(format!("empty source: {}", s.path)));
                }
                if bytes.len() > 1024 * 1024 {
                    return Err(IconError::Budget("source exceeds 1 MiB".into()));
                }
                loaded_bytes = loaded_bytes.saturating_add(bytes.len());
                if loaded_bytes > 16 * 1024 * 1024 {
                    return Err(IconError::Budget("manifest loaded source bytes".into()));
                }
                loaded.insert(s.path.clone(), bytes.clone());
                bytes
            };
            Ok(IconSource {
                bytes,
                path: s.path,
                kind: s.kind,
            })
        };
        let mut icons = Vec::new();
        for e in m.icons {
            let mut variants = Vec::new();
            for v in e.variants {
                variants.push(IconVariant {
                    logical_size: v.logical_size,
                    source: source(v.source)?,
                });
            }
            icons.push(IconDescriptor {
                key: IconRef::parse(format!("{}/{}", m.namespace, e.name))?,
                category: e.category,
                tags: e.tags,
                description: e.description,
                license: e.license,
                default_size: e.default_size,
                color_mode: e.color_mode,
                expected_view_box: e.expected_view_box,
                source: source(e.source)?,
                variants,
            });
        }
        let aliases = m
            .aliases
            .into_iter()
            .map(|(a, b)| {
                Ok((
                    IconRef::parse(format!("{}/{}", m.namespace, a))?,
                    IconRef::parse(format!("{}/{}", m.namespace, b))?,
                ))
            })
            .collect::<Result<_, IconError>>()?;
        Ok(Self {
            namespace: m.namespace,
            icons,
            aliases,
        })
    }
}

fn validate_package_path(path: &str) -> Result<(), IconError> {
    if path.is_empty()
        || path.len() > 1024
        || path.chars().any(char::is_control)
        || path.contains('\\')
        || path.contains(':')
        || path.starts_with('/')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        Err(IconError::Invalid(format!("package path {path}")))
    } else {
        Ok(())
    }
}

fn unique_aliases<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    struct Aliases;
    impl<'de> serde::de::Visitor<'de> for Aliases {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an alias object without duplicate keys")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut aliases = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, String>()? {
                if aliases.insert(key.clone(), value).is_some() {
                    return Err(serde::de::Error::custom(format!("duplicate alias: {key}")));
                }
            }
            Ok(aliases)
        }
    }
    deserializer.deserialize_map(Aliases)
}
