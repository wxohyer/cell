//! Static, canonical callable metadata. Parsing never instantiates a guest.
use crate::profile::{ModuleError, ModuleErrorKind};
use cell_blueprint_function::{
    CallableEffect, CallableKind, CallableStateModel, LibrarySpec, contract_digest,
};
use serde::{Deserialize, Deserializer};
use std::{collections::BTreeSet, fmt, marker::PhantomData};

mod object;

pub const PROFILE: &str = blueprint_definition::function_library::SCALAR_WASM_PROFILE;
pub const BUFFER_PROFILE: &str = blueprint_definition::function_library::BUFFER_WASM_PROFILE;
pub const TYPED_PROFILE: &str = blueprint_definition::function_library::TYPED_WASM_PROFILE;
pub const HOST_TASK_PROFILE: &str = blueprint_definition::function_library::HOST_TASK_WASM_PROFILE;
pub const SYNC_NUMBER_PROFILE: &str =
    blueprint_definition::function_library::SYNC_NUMBER_WASM_PROFILE;
pub const SYNC_NUMBER_ERRORS_PROFILE: &str =
    blueprint_definition::function_library::SYNC_NUMBER_ERRORS_WASM_PROFILE;

pub use blueprint_definition::function_library::{
    is_sync_number_profile, is_v1_callable_profile as supported_profile,
};

pub(crate) fn supported_abi_profile(abi_version: u32, profile: &str) -> bool {
    abi_version == cell_blueprint_function::guest::ABI_VERSION && supported_profile(profile)
}

pub const SECTION_NAME: &str = "cell.blueprint.functions.v1";
pub const MAX_SECTION_BYTES: usize = 1024 * 1024;

pub(crate) fn object_only<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Object<T> {
        type Value = T;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a JSON object")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<T, M::Error> {
            T::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_map(Object(PhantomData))
}

macro_rules! object_struct {
    ($(#[$meta:meta])* pub struct $name:ident { $(pub $field:ident: $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, serde::Serialize)]
        pub struct $name { $(pub $field: $ty),* }
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Fields { $($field: $ty),* }
                let value: Fields = crate::section::object_only(deserializer)?;
                Ok(Self { $($field: value.$field),* })
            }
        }
    };
}
pub(crate) use object_struct;

object_struct! {
    /// The final section repeats only the functions implemented in this module.
    pub struct ModuleSection {
        pub schema_version: u32,
        pub library: LibrarySpec,
        pub abi_version: u32,
        pub profile: String,
        pub entries: Vec<ModuleEntry>,
    }
}
object_struct! {
    pub struct ModuleEntry {
        pub function_id: String,
        pub contract_version: String,
        pub contract_digest: String,
        pub entry_key: u32,
    }
}

impl ModuleSection {
    pub fn decode(bytes: &[u8]) -> Result<Self, ModuleError> {
        if bytes.len() > MAX_SECTION_BYTES {
            return Err(ModuleError::new(
                ModuleErrorKind::Budget,
                "callable section exceeds 1 MiB",
            ));
        }
        let section: Self = serde_json::from_slice(bytes)
            .map_err(|error| ModuleError::new(ModuleErrorKind::Section, error.to_string()))?;
        section.validate()?;
        if section.canonical_bytes()? != bytes {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "callable section must use exact JCS JSON",
            ));
        }
        Ok(section)
    }
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, ModuleError> {
        self.validate()?;
        let bytes = serde_json_canonicalizer::to_vec(self)
            .map_err(|error| ModuleError::new(ModuleErrorKind::Section, error.to_string()))?;
        if bytes.len() > MAX_SECTION_BYTES {
            return Err(ModuleError::new(
                ModuleErrorKind::Budget,
                "callable section exceeds 1 MiB",
            ));
        }
        Ok(bytes)
    }
    pub fn validate(&self) -> Result<(), ModuleError> {
        // A v1 custom section cannot opt into a different ABI by changing its metadata.
        if !supported_abi_profile(self.abi_version, &self.profile) {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "unsupported section schema, ABI or profile",
            ));
        }
        self.validate_projection()
    }

    /// Validate a stored descriptor. Only ValidatedModule can establish that the
    /// descriptor matches the executable bytes, including the v2 object API.
    pub fn validate_projection(&self) -> Result<(), ModuleError> {
        let invalid = |message| ModuleError::new(ModuleErrorKind::Contract, message);
        if self.schema_version != 1
            || !blueprint_definition::function_library::is_callable_abi_profile(
                self.abi_version,
                &self.profile,
            )
        {
            return Err(ModuleError::new(
                ModuleErrorKind::Section,
                "unsupported section schema, ABI or profile",
            ));
        }
        self.library
            .validate(Default::default())
            .map_err(|error| invalid(error.to_string()))?;
        blueprint_definition::function_library::validate_wasm_library_profile(
            &self.library,
            &self.profile,
        )
        .map_err(|error| invalid(error.to_string()))?;
        if self.library.functions.is_empty() || self.entries.len() != self.library.functions.len() {
            return Err(invalid(
                "entries must exactly cover a nonempty module function set".into(),
            ));
        }
        let mut functions = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for entry in &self.entries {
            if self.profile == cell_blueprint_function::NODE_V2_WASM_PROFILE
                && entry.entry_key as usize >= self.entries.len()
            {
                return Err(invalid(
                    "object entry index exceeds the module layout".into(),
                ));
            }
            if !functions.insert(&entry.function_id) || !keys.insert(entry.entry_key) {
                return Err(invalid("duplicate function or entry key".into()));
            }
            let function = self
                .library
                .functions
                .iter()
                .find(|function| function.id == entry.function_id)
                .ok_or_else(|| invalid("entry names an absent function".into()))?;
            if !is_sync_number_profile(&self.profile)
                && (function.call_kind != CallableKind::Task
                    || function.effect != CallableEffect::Compute
                    || function.state_model != CallableStateModel::Invocation
                    || (self.profile.as_str() != HOST_TASK_PROFILE
                        && !function.capabilities.is_empty()))
            {
                return Err(invalid(
                    "guest profile requires host-free compute Tasks with invocation state".into(),
                ));
            }
            if entry.contract_version != function.version
                || entry.contract_digest
                    != contract_digest(&self.library, &function.id)
                        .map_err(|error| invalid(error.to_string()))?
            {
                return Err(invalid(
                    "entry version/digest differs from actual static function contract".into(),
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod numeric_tests {
    use super::*;
    use cell_blueprint_function::ScalarType;
    #[test]
    fn number32_static_section_is_distinct_and_checks_rounded_defaults() {
        let mut library: LibrarySpec = serde_json::from_str(include_str!(
            "../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        library.functions[0].call_kind = CallableKind::Task;
        let before = contract_digest(&library, "lerp").unwrap();
        library.functions[0].inputs[0].value_type = ScalarType::Number32;
        library.functions[0].outputs[0].value_type = ScalarType::Number32;
        let digest = contract_digest(&library, "lerp").unwrap();
        assert_ne!(before, digest);
        let mut section = ModuleSection {
            schema_version: 1,
            library,
            abi_version: 1,
            profile: PROFILE.into(),
            entries: vec![ModuleEntry {
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: digest,
                entry_key: 0,
            }],
        };
        let bytes = section.canonical_bytes().unwrap();
        assert_eq!(ModuleSection::decode(&bytes).unwrap(), section);
        section.library.functions[0].inputs[0].default =
            Some(blueprint_definition::AuthorValue::Number(f64::MAX));
        assert!(section.validate().is_err());
    }
}
