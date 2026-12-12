//! The package descriptor is derived solely from the validated object API.
//! It is never written back into the executable as a v1 callable section.
use super::{ModuleEntry, ModuleError, ModuleErrorKind, ModuleSection};
use crate::unified_v2::ValidatedNodeV2Module;
use blueprint_definition::{AuthorValue, function_library::*};
use cell_blueprint_function::{
    contract_digest,
    object::{Field, MAX_EVENTS, Method, ObjectApi, Receiver},
};
use sha2::{Digest, Sha256};

#[cfg(test)]
mod tests;

fn port_key(role: &str, key: &str) -> String {
    if role.len() + 1 + key.len() <= 64 {
        format!("{role}_{key}")
    } else {
        // A normal key starts with a letter. Reserve a second underscore
        // for long keys, retaining 224 bits of their digest and the full label.
        let digest = format!("{:x}", Sha256::digest(key.as_bytes()));
        format!("{role}__{}", &digest[..56])
    }
}

fn port(role: &str, field: &Field) -> CallablePortSpec {
    CallablePortSpec {
        key: port_key(role, &field.key),
        name: if role == "state" {
            format!("状态 · {}", field.key)
        } else {
            field.key.clone()
        },
        value_type: field.ty,
        default: None,
        constraints: field.constraints.clone(),
    }
}

fn callable(api: &ObjectApi, method: Option<&Method>) -> CallableSpec {
    let (id, inputs, action) = match method {
        Some(method) => (
            &method.id,
            &method.inputs,
            match method.receiver {
                Receiver::Read => "读取",
                Receiver::Write => "更新",
            },
        ),
        None => (&api.constructor, &api.fields, "创建"),
    };
    let mut outputs: Vec<_> = api.fields.iter().map(|f| port("state", f)).collect();
    let mut errors = Vec::new();
    if let Some(method) = method {
        outputs.extend(method.outputs.iter().map(|f| port("output", f)));
        outputs.extend(method.emits.iter().map(|event| CallablePortSpec {
            key: port_key("event", event),
            name: format!("事件次数 · {event}"),
            value_type: ScalarType::Integer,
            default: None,
            constraints: ScalarConstraints::Integer {
                min: Some(0),
                max: Some(MAX_EVENTS as i64),
            },
        }));
        errors.extend(method.errors.iter().map(|error| CallableErrorSpec {
            code: format!("{}.{error}", api.library.id),
            name: error.clone(),
            description: String::new(),
            retryable: false,
        }));
    }
    CallableSpec {
        id: id.clone(),
        version: api.library.version.clone(),
        name: format!("{}.{id}", api.key),
        category: api.key.clone(),
        description: format!("{action} {} 对象，输出当前状态。", api.key),
        effect: CallableEffect::Compute,
        call_kind: CallableKind::Task,
        determinism: CallableDeterminism::Unspecified,
        query_epoch: QueryEpoch::None,
        state_model: CallableStateModel::Invocation,
        host_context: None,
        inputs: inputs.iter().map(|f| port("input", f)).collect(),
        parameters: vec![CallableParameterSpec {
            key: OBJECT_SLOT_KEY.into(),
            name: "对象槽".into(),
            value_type: ScalarType::String,
            default: Some(AuthorValue::String(OBJECT_SLOT_DEFAULT.into())),
            constraints: ScalarConstraints::String {
                max_bytes: OBJECT_SLOT_MAX_BYTES,
            },
        }],
        outputs,
        capabilities: Vec::new(),
        errors,
    }
}

impl ModuleSection {
    pub(crate) fn from_object(module: &ValidatedNodeV2Module) -> Result<Self, ModuleError> {
        let api = module.object_api().ok_or_else(|| {
            ModuleError::new(
                ModuleErrorKind::Section,
                "a packaged v2 module requires an object API section",
            )
        })?;
        let library = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
            id: api.library.id.clone(),
            namespace: api.library.namespace,
            version: api.library.version.clone(),
            name: api.library.id.clone(),
            description: String::new(),
            functions: std::iter::once(callable(api, None))
                .chain(api.methods.iter().map(|m| callable(api, Some(m))))
                .collect(),
            types: Vec::new(),
        };
        let entries = module
            .manifest()
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                Ok(ModuleEntry {
                    function_id: node.id.clone(),
                    contract_version: api.library.version.clone(),
                    contract_digest: contract_digest(&library, &node.id)
                        .map_err(|e| ModuleError::new(ModuleErrorKind::Contract, e.to_string()))?,
                    entry_key: index as u32,
                })
            })
            .collect::<Result<_, ModuleError>>()?;
        let section = Self {
            schema_version: 1,
            library,
            abi_version: NODE_V2_ABI_VERSION,
            profile: NODE_V2_WASM_PROFILE.into(),
            entries,
        };
        section.validate_projection()?;
        Ok(section)
    }
}
