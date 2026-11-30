//! Borrowed semantic PinType argument projection. This is the domain argument
//! codec, shared by signature planning and the actual typed edit. No JSON Value,
//! author object or typed-ID String is constructed to discover a signature.
use super::*;
use serde::Deserialize;
#[derive(Debug)]
struct InlineError;
impl std::fmt::Display for InlineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid inline enum")
    }
}
impl std::error::Error for InlineError {}
impl serde::de::Error for InlineError {
    fn custom<T: std::fmt::Display>(_: T) -> Self {
        Self
    }
}
fn invalid() -> ProjectCommandError {
    failure("invalid typed pin type argument")
}
fn nibble(b: u8) -> Result<u8, ProjectCommandError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        _ => Err(invalid()),
    }
}
/// The same canonical key escape grammar as semantic_to_json, checked without
/// allocating the decoded unknown field. Declared PinType keys are ordinary
/// ASCII names; canonical escaped keys can therefore only be unknown fields.
fn validate_key(name: &str) -> Result<(), ProjectCommandError> {
    if name.split('.').any(|segment| {
        let mut bytes = segment.bytes();
        !bytes.next().is_some_and(|b| b.is_ascii_lowercase())
            || !bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    }) {
        return Err(invalid());
    }
    let key = name.strip_prefix("behavior.").ok_or_else(invalid)?;
    let Some(hex) = key.strip_prefix("json_") else {
        return Ok(());
    };
    if hex.len() % 2 != 0 {
        return Err(invalid());
    }
    let mut prefix = [0; 5];
    let mut count = 0;
    let mut ordinary = true;
    let mut segment_start = true;
    let mut utf8 = [0; 4];
    let mut used = 0;
    let mut total = 0;
    for pair in hex.as_bytes().chunks_exact(2) {
        let b = (nibble(pair[0])? << 4) | nibble(pair[1])?;
        if count < 5 {
            prefix[count] = b;
        }
        count += 1;
        if used == 0 {
            total = match b {
                0..=127 => 0,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return Err(invalid()),
            };
            if total != 0 {
                utf8[0] = b;
                used = 1;
            }
        } else {
            utf8[used] = b;
            used += 1;
            if used == total {
                std::str::from_utf8(&utf8[..used]).map_err(|_| invalid())?;
                used = 0;
            }
        }
        if b == b'.' {
            if segment_start {
                ordinary = false;
            }
            segment_start = true;
        } else {
            ordinary &= if segment_start {
                b.is_ascii_lowercase()
            } else {
                b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
            };
            segment_start = false;
        }
    }
    if used != 0 {
        return Err(invalid());
    }
    ordinary &= !segment_start;
    if ordinary && !(count >= 5 && &prefix == b"json_") {
        return Err(invalid());
    }
    Ok(())
}
fn validate_json(value: SignatureArgument<'_>) -> Result<(), ProjectCommandError> {
    use cell_semantics::SemanticValueKind as Kind;
    match value.kind() {
        Some(Kind::Null) => Ok(()),
        Some(Kind::Bool) if value.boolean().is_some() => Ok(()),
        Some(Kind::Integer) if value.integer().is_some() => Ok(()),
        Some(Kind::Number) if value.number().is_some_and(f64::is_finite) => Ok(()),
        Some(Kind::Text) if value.text().is_some() => Ok(()),
        Some(Kind::List) => {
            for item in value.items().ok_or_else(invalid)? {
                validate_json(item)?;
            }
            Ok(())
        }
        Some(Kind::Object) => {
            for (name, item) in value.fields().ok_or_else(invalid)? {
                if !value.is_plain() {
                    validate_key(name)?;
                }
                validate_json(item)?;
            }
            Ok(())
        }
        _ => Err(invalid()),
    }
}
fn text(value: SignatureArgument<'_>) -> Result<&str, ProjectCommandError> {
    value.text().ok_or_else(invalid)
}
fn fields<'a>(
    value: SignatureArgument<'a>,
    names: &[&str],
) -> Result<InlineFields<'a>, ProjectCommandError> {
    let mut result = [None; 3];
    let plain = value.is_plain();
    let fields = value.fields().ok_or_else(invalid)?;
    for (name, value) in fields {
        if let Some(index) = names.iter().position(|field| {
            if plain {
                name == *field
            } else {
                name.strip_prefix("behavior.") == Some(*field)
            }
        }) {
            result[index] = Some(value);
        }
    }
    if result[..names.len()].iter().any(Option::is_none) {
        return Err(invalid());
    }
    Ok(InlineFields(result))
}
struct InlineFields<'a>([Option<SignatureArgument<'a>>; 3]);
impl<'a> InlineFields<'a> {
    fn get(&self, index: usize) -> SignatureArgument<'a> {
        self.0[index].expect("validated inline field")
    }
}
#[cfg(test)]
pub(super) fn parse(value: &SemanticValue) -> Result<PinType, ProjectCommandError> {
    parse_argument(SignatureArgument::Typed(value))
}
pub(super) fn parse_argument(value: SignatureArgument<'_>) -> Result<PinType, ProjectCommandError> {
    validate_json(value)?;
    if let Some(name) = value.text() {
        return PinType::deserialize(
            serde::de::value::BorrowedStrDeserializer::<InlineError>::new(name),
        )
        .map_err(|_| invalid());
    }
    let plain = value.is_plain();
    let mut variants = value.fields().ok_or_else(invalid)?;
    if variants.len() != 1 {
        return Err(invalid());
    }
    let (name, value) = variants.next().expect("one variant");
    let name = if plain {
        name
    } else {
        name.strip_prefix("behavior.").ok_or_else(invalid)?
    };
    Ok(match name {
        "named_type" => PinType::NamedType(text(value)?.parse().map_err(|_| invalid())?),
        "imported_type" => {
            let f = fields(value, &["import", "type_id"])?;
            PinType::ImportedType {
                import: text(f.get(0))?.parse().map_err(|_| invalid())?,
                type_id: text(f.get(1))?.parse().map_err(|_| invalid())?,
            }
        }
        "library_type" => {
            let f = fields(value, &["import", "type_id"])?;
            PinType::LibraryType {
                import: text(f.get(0))?.parse().map_err(|_| invalid())?,
                type_id: text(f.get(1))?.parse().map_err(|_| invalid())?,
            }
        }
        "imported_library_type" => {
            let f = fields(value, &["import", "library", "type_id"])?;
            PinType::ImportedLibraryType {
                import: text(f.get(0))?.parse().map_err(|_| invalid())?,
                library: text(f.get(1))?.parse().map_err(|_| invalid())?,
                type_id: text(f.get(2))?.parse().map_err(|_| invalid())?,
            }
        }
        _ => {
            if !value.is_null() {
                return Err(invalid());
            }
            PinType::deserialize(
                serde::de::value::BorrowedStrDeserializer::<InlineError>::new(name),
            )
            .map_err(|_| invalid())?
        }
    })
}
pub(super) fn comparison(value: &str) -> Result<CompareMode, ProjectCommandError> {
    CompareMode::deserialize(serde::de::value::BorrowedStrDeserializer::<InlineError>::new(value))
        .map_err(|_| failure("invalid comparison"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn parity(value: &SemanticValue) {
        let old = crate::public_interface::parse_pin_type_semantic(value);
        let new = parse(value);
        let wire = serde_json::to_value(value).unwrap();
        assert_eq!(
            parse_argument(SignatureArgument::Wire(&wire)).as_ref().ok(),
            old.as_ref().ok()
        );
        let sequence = serde_json::json!([
            wire["kind"],
            wire.get("value").unwrap_or(&serde_json::Value::Null)
        ]);
        let decoded: SemanticValue = serde_json::from_value(sequence.clone()).unwrap();
        assert_eq!(&decoded, value);
        assert_eq!(
            parse_argument(SignatureArgument::Wire(&sequence))
                .as_ref()
                .ok(),
            old.as_ref().ok()
        );
        assert_eq!(
            new.as_ref().ok(),
            old.as_ref().ok(),
            "semantic type codec parity: {value:?}, old={old:?}, new={new:?}"
        );
    }
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn borrowed_type_arguments_match_the_current_owning_argument_codec() {
        let mut ids = SequenceIdGenerator::new(994_720_000);
        let ty = ids.generate();
        let import = ids.generate();
        let library = ids.generate();
        for value in [
            PinType::Flow,
            PinType::Boolean,
            PinType::Integer,
            PinType::Number,
            PinType::String,
            PinType::Text,
            PinType::Color,
            PinType::Name,
            PinType::Vector,
            PinType::Object,
            PinType::Handle,
            PinType::Resource,
            PinType::Bytes,
            PinType::Any,
            PinType::NamedType(ty),
            PinType::ImportedType {
                import,
                type_id: ty,
            },
            PinType::LibraryType {
                import: library,
                type_id: ty,
            },
            PinType::ImportedLibraryType {
                import,
                library,
                type_id: ty,
            },
        ] {
            let semantic = crate::public_interface::pin_type_semantic(value);
            let (actual,peak,_)=crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||parse(&semantic).unwrap());
            assert_eq!(actual, value);
            assert_eq!(peak, 0, "borrowed PinType projection must not own IDs/JSON");
            parity(&semantic);
        }
        let valid = crate::public_interface::pin_type_semantic(PinType::ImportedType {
            import,
            type_id: ty,
        });
        let SemanticValue::Object(mut outer) = valid.clone() else {
            panic!("nominal schema")
        };
        let body = outer.values_mut().next().unwrap();
        let SemanticValue::Object(fields) = body else {
            panic!("nominal fields")
        };
        fields.insert(
            "behavior.extra".parse().unwrap(),
            SemanticValue::Text("ignored current field".into()),
        );
        fields.insert(
            "behavior.json_636f6e74726f6c3a".parse().unwrap(),
            SemanticValue::Null,
        );
        parity(&SemanticValue::Object(outer.clone()));
        let body = outer.values_mut().next().unwrap();
        let SemanticValue::Object(fields) = body else {
            unreachable!()
        };
        fields.insert(
            "behavior.import".parse().unwrap(),
            SemanticValue::Text(library.to_string()),
        );
        parity(&SemanticValue::Object(outer));
        // serde_json Value's external struct variants are map-only. GraphData's
        // separate accepted struct-sequence rule cannot broaden this argument.
        let sequence = SemanticValue::Object(std::collections::BTreeMap::from([(
            "behavior.imported_type".parse().unwrap(),
            SemanticValue::List(vec![
                SemanticValue::Text(import.to_string()),
                SemanticValue::Text(ty.to_string()),
            ]),
        )]));
        parity(&sequence);
        assert!(parse(&sequence).is_err());
        let noncanonical = SemanticValue::Object(std::collections::BTreeMap::from([(
            "behavior.json_6e616d65645f74797065".parse().unwrap(),
            SemanticValue::Text(ty.to_string()),
        )]));
        parity(&noncanonical);
        assert!(parse(&noncanonical).is_err());
        let unit = SemanticValue::Object(std::collections::BTreeMap::from([(
            "behavior.number".parse().unwrap(),
            SemanticValue::Null,
        )]));
        parity(&unit);
    }
}
