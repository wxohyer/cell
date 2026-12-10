//! Predecode inspection of the one Program source path. This visitor borrows
//! JSON strings, builds no DTO/Value and does not resolve any external source.
use super::json_owning::JsonOwning;
use super::type_resolution_cost::{TypeResolutionMetrics, digest_bound, identity_scan};
use super::*;
// Positional serde navigation below covers the existing struct-sequence
// acceptance as well as maps. New author fields require a fresh mapping audit.
const _: fn(BlueprintDefinition) = |definition| {
    let BlueprintDefinition {
        types: _,
        id: _,
        graphs: _,
        main_event_graph: _,
        variables: _,
        events: _,
        interfaces: _,
        handlers: _,
        bindings: _,
        imports: _,
        library_imports: _,
    } = definition;
};
const _: fn(BlueprintProgramDocument) = |document| {
    let BlueprintProgramDocument {
        schema_id: _,
        schema_version: _,
        main_graph: _,
        attachment:
            BehaviorAttachment {
                slot_id: _,
                slot: _,
                source,
            },
    } = document;
    match source {
        BehaviorSource::Inline { definition: _ }
        | BehaviorSource::Shared {
            resource: _,
            definition: _,
        } => (),
    }
};
const _: fn(blueprint_definition::LibraryImport) = |import| {
    let blueprint_definition::LibraryImport {
        reference_owner: _,
        id: _,
        library: _,
        callables: _,
        package_source: _,
    } = import;
};
const _: fn(blueprint_definition::function_library::LibrarySpec) = |library| {
    let blueprint_definition::function_library::LibrarySpec {
        schema_id: _,
        schema_version: _,
        id: _,
        namespace: _,
        version: _,
        name: _,
        description: _,
        functions: _,
        types: _,
    } = library;
};
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Root,
    Attachment,
    Source,
    Definition,
    Imports,
    Import,
    Library,
    Types,
    Id,
    Version,
    Namespace,
    Package,
    Other,
}
#[derive(Clone, Copy)]
enum Key {
    Attachment,
    Source,
    Definition,
    Imports,
    Library,
    Package,
    Types,
    Id,
    Version,
    Namespace,
    Other,
}
struct KeySeed<'a>(Option<&'a mut JsonOwning>);
impl<'de> DeserializeSeed<'de> for KeySeed<'_> {
    type Value = Key;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Key, D::Error> {
        d.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for KeySeed<'_> {
    type Value = Key;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON key")
    }
    fn visit_str<E: serde::de::Error>(self, key: &str) -> Result<Key, E> {
        if let Some(shape) = self.0 {
            shape.string(key.len()).map_err(E::custom)?;
        }
        Ok(match key {
            "attachment" => Key::Attachment,
            "source" => Key::Source,
            "definition" => Key::Definition,
            "library_imports" => Key::Imports,
            "library" => Key::Library,
            "package_source" => Key::Package,
            "types" => Key::Types,
            "id" => Key::Id,
            "version" => Key::Version,
            "namespace" => Key::Namespace,
            _ => Key::Other,
        })
    }
}
#[derive(Default)]
struct Probe {
    shape: Option<JsonOwning>,

    id_len: usize,
    version_len: usize,
    types: u64,
}
impl Probe {
    fn fee(self) -> Result<TypeResolutionMetrics, ProjectCommandError> {
        let mut fee = identity_scan(self.id_len, self.version_len)?;
        if let Some(shape) = self.shape {
            // Every type member is an array element. Including unrelated
            // library lists only raises this raw predecode reservation.
            fee.merge(digest_bound(shape, self.types, shape.list_elements)?)?;
        }
        fee.library_records = 1;
        Ok(fee)
    }
}
struct RawSeed<'a> {
    place: Place,
    shape: Option<&'a mut JsonOwning>,
    probe: &'a mut Probe,
    total: &'a mut TypeResolutionMetrics,
    depth: usize,
}
impl<'de> DeserializeSeed<'de> for RawSeed<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(mut self, d: D) -> Result<(), D::Error> {
        if self.depth >= 128 {
            return Err(serde::de::Error::custom(
                "type resolution JSON depth budget",
            ));
        }
        if let Some(shape) = self.shape.as_deref_mut() {
            shape.value().map_err(serde::de::Error::custom)?;
        }
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for RawSeed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded Program source")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<(), E> {
        if let Some(shape) = self.shape {
            shape.string(value.len()).map_err(E::custom)?;
        }
        match self.place {
            Place::Id => self.probe.id_len = value.len(),
            Place::Version => self.probe.version_len = value.len(),
            _ => {}
        }
        Ok(())
    }
    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<(), A::Error> {
        if self.place == Place::Imports {
            loop {
                let mut probe = Probe::default();
                if seq
                    .next_element_seed(RawSeed {
                        place: Place::Import,
                        shape: None,
                        probe: &mut probe,
                        total: self.total,
                        depth: self.depth + 1,
                    })?
                    .is_none()
                {
                    break;
                }
                self.total
                    .merge(probe.fee().map_err(serde::de::Error::custom)?)
                    .map_err(serde::de::Error::custom)?;
            }
            return Ok(());
        }
        let mut count = 0u64;
        loop {
            let place = match (self.place, count) {
                (Place::Root, 2) => Place::Attachment,
                (Place::Attachment, 1) => Place::Source,
                (Place::Source, 1) => Place::Definition,
                (Place::Definition, 0) => Place::Types,
                (Place::Definition, 10) => Place::Imports,
                (Place::Import, 2) => Place::Library,
                (Place::Import, 4) => Place::Package,
                (Place::Library, 2) => Place::Id,
                (Place::Library, 3) => Place::Namespace,
                (Place::Library, 4) => Place::Version,
                (Place::Library, 8) => Place::Types,
                _ => Place::Other,
            };
            // Reserve inline Value vector slots only for an actual element,
            // after deserialize reports Some; scalar/body visits own no slot.
            let present = if self.place == Place::Import && place == Place::Library {
                let mut shape = JsonOwning {
                    bytes: size_of::<serde_json::Value>() as u64 + 32,
                    ..Default::default()
                };
                let present = seq
                    .next_element_seed(RawSeed {
                        place: Place::Library,
                        shape: Some(&mut shape),
                        probe: self.probe,
                        total: self.total,
                        depth: self.depth + 1,
                    })?
                    .is_some();
                if present {
                    self.probe.shape = Some(shape);
                }
                present
            } else if self.place == Place::Definition && place == Place::Types {
                let mut shape = JsonOwning {
                    bytes: size_of::<serde_json::Value>() as u64 + 32,
                    ..Default::default()
                };
                let mut probe = Probe::default();
                let present = seq
                    .next_element_seed(RawSeed {
                        place: Place::Types,
                        shape: Some(&mut shape),
                        probe: &mut probe,
                        total: self.total,
                        depth: self.depth + 1,
                    })?
                    .is_some();
                if present {
                    self.total
                        .merge(
                            digest_bound(shape, probe.types, shape.list_elements)
                                .map_err(serde::de::Error::custom)?,
                        )
                        .map_err(serde::de::Error::custom)?;
                }
                present
            } else {
                seq.next_element_seed(RawSeed {
                    place,
                    shape: self.shape.as_deref_mut(),
                    probe: self.probe,
                    total: self.total,
                    depth: self.depth + 1,
                })?
                .is_some()
            };
            if !present {
                break;
            }
            count = count
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("type resolution list count overflow"))?;
        }
        if let Some(shape) = self.shape {
            shape.list_elements = shape
                .list_elements
                .checked_add(count)
                .ok_or_else(|| serde::de::Error::custom("type resolution list count overflow"))?;
            shape
                .add(
                    count
                        .checked_mul(4 * size_of::<serde_json::Value>() as u64 + 128)
                        .ok_or_else(|| {
                            serde::de::Error::custom("type resolution vector bound overflow")
                        })?,
                )
                .map_err(serde::de::Error::custom)?;
        }
        if self.place == Place::Types {
            self.probe.types = count;
        }
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<(), A::Error> {
        let mut count = 0u64;
        while let Some(key) = map.next_key_seed(KeySeed(self.shape.as_deref_mut()))? {
            count = count
                .checked_add(1)
                .ok_or_else(|| serde::de::Error::custom("type resolution object count overflow"))?;
            let place = match (self.place, key) {
                (Place::Root, Key::Attachment) => Place::Attachment,
                (Place::Attachment, Key::Source) => Place::Source,
                (Place::Source, Key::Definition) => Place::Definition,
                (Place::Definition, Key::Imports) => Place::Imports,
                (Place::Definition, Key::Types) => Place::Types,
                (Place::Import, Key::Package) => Place::Package,
                (Place::Library, Key::Id) => Place::Id,
                (Place::Library, Key::Version) => Place::Version,
                (Place::Library, Key::Namespace) => Place::Namespace,
                (Place::Library, Key::Types) => Place::Types,
                _ => Place::Other,
            };
            if self.place == Place::Import && matches!(key, Key::Library) {
                let mut shape = JsonOwning {
                    bytes: size_of::<serde_json::Value>() as u64 + 32,
                    ..Default::default()
                };
                map.next_value_seed(RawSeed {
                    place: Place::Library,
                    shape: Some(&mut shape),
                    probe: self.probe,
                    total: self.total,
                    depth: self.depth + 1,
                })?;
                self.probe.shape = Some(shape);
            } else if self.place == Place::Definition && place == Place::Types {
                let mut shape = JsonOwning {
                    bytes: size_of::<serde_json::Value>() as u64 + 32,
                    ..Default::default()
                };
                let mut probe = Probe::default();
                map.next_value_seed(RawSeed {
                    place: Place::Types,
                    shape: Some(&mut shape),
                    probe: &mut probe,
                    total: self.total,
                    depth: self.depth + 1,
                })?;
                self.total
                    .merge(
                        digest_bound(shape, probe.types, shape.list_elements)
                            .map_err(serde::de::Error::custom)?,
                    )
                    .map_err(serde::de::Error::custom)?;
            } else if self.shape.is_some() || place != Place::Other {
                map.next_value_seed(RawSeed {
                    place,
                    shape: self.shape.as_deref_mut(),
                    probe: self.probe,
                    total: self.total,
                    depth: self.depth + 1,
                })?;
            } else {
                map.next_value::<serde::de::IgnoredAny>()?;
            }
        }
        if let Some(shape) = self.shape {
            shape.map(count).map_err(serde::de::Error::custom)?;
        }
        Ok(())
    }
}
/// Prepay parser work/scratch before reading raw input. All real library
/// records contribute, including unmatched/unknown publications; the caller
/// later multiplies by the actual catalog's nominal source uses. No source is
/// guessed and no owning LibrarySpec/AuthorValue/JSON tree is constructed.
#[cfg(test)]
pub(super) fn inspect(
    bytes: &[u8],
    reserve: impl FnMut(blueprint::CatalogPreparationCost) -> Result<(), ProjectCommandError>,
) -> Result<TypeResolutionMetrics, ProjectCommandError> {
    inspect_root(bytes, super::OpeningRoot::Program, reserve)
}
pub(super) fn inspect_root(
    bytes: &[u8],
    root: super::OpeningRoot,
    mut reserve: impl FnMut(blueprint::CatalogPreparationCost) -> Result<(), ProjectCommandError>,
) -> Result<TypeResolutionMetrics, ProjectCommandError> {
    let len = bytes.len() as u64;
    reserve(blueprint::CatalogPreparationCost {
        work_units: len
            .checked_mul(32)
            .ok_or_else(|| invalid("type source scanner work overflow"))?,
        staged_bytes: len
            .checked_mul(2)
            .and_then(|n| n.checked_add(512))
            .ok_or_else(|| invalid("type source scanner scratch overflow"))?,
    })?;
    let mut total = TypeResolutionMetrics::default();
    let mut probe = Probe::default();
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    RawSeed {
        place: match root {
            super::OpeningRoot::Program | super::OpeningRoot::PagedProgram => Place::Root,
            super::OpeningRoot::Definition => Place::Definition,
        },
        shape: None,
        probe: &mut probe,
        total: &mut total,
        depth: 0,
    }
    .deserialize(&mut decoder)
    .map_err(|e| invalid(e.to_string()))?;
    decoder.end().map_err(|e| invalid(e.to_string()))?;
    // This source traversal ceiling is derived from actual raw shape, and is
    // prepaid again before the later typed owning-shape serializer runs.
    total.shape_visit_work = total
        .shape_visit_work
        .checked_add(
            len.checked_mul(32)
                .ok_or_else(|| invalid("type source visit work overflow"))?,
        )
        .ok_or_else(|| invalid("type source visit work overflow"))?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_definition::function_library::{
        FUNCTION_LIBRARY_SCHEMA_ID, FUNCTION_LIBRARY_SCHEMA_VERSION, LibrarySpec,
    };
    fn library(id: &str, byte: u8) -> LibrarySpec {
        LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: FUNCTION_LIBRARY_SCHEMA_VERSION,
            id: id.into(),
            namespace: cell_id::CellId::from_bytes([byte; 16]).unwrap(),
            version: "7.8.9".into(),
            name: "Unknown source shape".into(),
            description: "escaped \"文本\"".into(),
            functions: vec![],
            types: vec![blueprint_definition::TypeDeclaration {
                id: blueprint_definition::TypeId::from_raw(
                    cell_id::CellId::from_bytes([byte + 1; 16]).unwrap(),
                ),
                name: "Values".into(),
                body: TypeDeclarationKind::Array {
                    element: PinType::Number,
                    max_items: 4,
                    element_numeric: None,
                },
            }],
        }
    }
    fn inspect_value(value: &serde_json::Value) -> TypeResolutionMetrics {
        inspect(&serde_json::to_vec(value).unwrap(), |_| Ok(())).unwrap()
    }
    #[test]
    fn unknown_library_shapes_count_and_strict_library_sequences_remain_rejected() {
        let libraries = [
            library("test.external.alpha", 20),
            library("test.external.beta", 30),
        ];
        let library_values = libraries
            .iter()
            .map(|library| serde_json::to_value(library).unwrap())
            .collect::<Vec<_>>();
        let document = serde_json::json!({"attachment":{"source":{"definition":{"types":[],"library_imports":[
            {"library":library_values[0], "package_source":{"project":"untrusted", "asset":"untrusted", "revision":"untrusted"}},
            {"library":library_values[1], "package_source":null}
        ]}}}});
        let raw = inspect_value(&document);
        assert_eq!(raw.library_records, 2);
        for library in &libraries {
            let fee = digest_bound(
                json_owning::measure(library).unwrap(),
                library.types.len() as u64,
                1,
            )
            .unwrap();
            assert!(
                raw.work >= fee.work && raw.stage >= fee.stage,
                "raw={raw:?} fee={fee:?}"
            );
        }
        let fields = [
            "schema_id",
            "schema_version",
            "id",
            "namespace",
            "version",
            "name",
            "description",
            "functions",
            "types",
        ];
        let library_sequence = serde_json::Value::Array(
            fields
                .iter()
                .map(|field| library_values[0][*field].clone())
                .collect(),
        );
        // The predecoder can conservatively count arbitrary sequences, while
        // the current strict library codec still rejects them. This is not an
        // accepted library representation or a compatibility reader.
        assert!(serde_json::from_value::<LibrarySpec>(library_sequence.clone()).is_err());
        let mut sequence_document = document.clone();
        sequence_document["attachment"]["source"]["definition"]["library_imports"][0] =
            serde_json::json!([null, "import", library_sequence, [], null]);
        let sequence = inspect_value(&sequence_document);
        assert_eq!(sequence.library_records, 2);
        assert!(sequence.work > 0 && sequence.shape_visit_work > 0);
        // Local author type declarations share the same structural fee model.
        let mut local =
            serde_json::json!({"attachment":{"source":{"definition":{"library_imports":[]}}}});
        local["attachment"]["source"]["definition"]["types"] =
            serde_json::to_value(&libraries[0].types).unwrap();
        let local_fee = inspect_value(&local);
        assert_eq!(local_fee.library_records, 0);
        assert!(local_fee.work > 0 && local_fee.stage > 0);
    }
    #[test]
    fn raw_parser_reservation_rejects_before_reading_payload() {
        let expected =
            ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, "raw parser denied");
        let error = inspect(b"not even valid JSON", |_| Err(expected.clone())).unwrap_err();
        assert_eq!(error, expected);
    }
}
