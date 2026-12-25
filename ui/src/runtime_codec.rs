//! Strict, bounded published UI data. This contains no author behavior body or
//! constructor expression cache; constructor values travel in compiled plans.
use crate::runtime::{UiRuntimeData, UiStructureError};
use crate::{LayoutBudget, UiLayoutNode, UiNodeId, UiPublicSlot, UiPublicSlotId};
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, DeserializeSeed, MapAccess, SeqAccess, Visitor},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::Write,
};

pub const UI_RUNTIME_SCHEMA_ID: &str = "cell.ui_runtime";
pub const UI_RUNTIME_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiRuntimeCodecError {
    pub field: String,
    pub reason: String,
}
impl UiRuntimeCodecError {
    pub fn new(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            reason: reason.into(),
        }
    }
}
impl fmt::Display for UiRuntimeCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}
impl std::error::Error for UiRuntimeCodecError {}
impl From<UiStructureError> for UiRuntimeCodecError {
    fn from(e: UiStructureError) -> Self {
        Self::new(e.field, e.reason)
    }
}
fn codec(e: impl fmt::Display) -> UiRuntimeCodecError {
    UiRuntimeCodecError::new("ui_runtime", e.to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound(deserialize = "R: Deserialize<'de>"))]
struct RuntimeWire<R> {
    plot_curves: Vec<crate::plot::PlotCurveBinding>,
    #[serde(default)]
    property_bindings: Vec<crate::binding::UiPropertyBinding>,
    schema_id: String,
    schema_version: u32,
    root: UiNodeId,
    #[serde(deserialize_with = "crate::resource::unique_map")]
    nodes: BTreeMap<UiNodeId, UiLayoutNode<R>>,
    stylesheet: String,
    #[serde(deserialize_with = "crate::resource::unique_map")]
    public_slots: BTreeMap<UiPublicSlotId, UiPublicSlot>,
}
#[derive(Serialize)]
struct RuntimeWireRef<'a, R> {
    plot_curves: &'a [crate::plot::PlotCurveBinding],
    #[serde(skip_serializing_if = "slice_empty")]
    property_bindings: &'a [crate::binding::UiPropertyBinding],
    schema_id: &'static str,
    schema_version: u32,
    root: UiNodeId,
    nodes: &'a BTreeMap<UiNodeId, UiLayoutNode<R>>,
    stylesheet: &'a str,
    public_slots: &'a BTreeMap<UiPublicSlotId, UiPublicSlot>,
}

fn slice_empty<T>(value: &&[T]) -> bool {
    value.is_empty()
}

/// The host must resolve every resource in the complete tree against its exact
/// package closure. The returned identity also checks constructor endpoint scope.
/// This validates each instance, including repeated uses; no paging/truncation or
/// recursive project/resource fetching occurs in this codec.
/// Publication may call this before removing author constructor caches. Wire
/// encoding/decoding requires those caches to be empty.
pub fn validate_runtime_references<R>(
    data: &UiRuntimeData<R>,
    mut resolve: impl FnMut(&R) -> Result<cell_id::CellId, UiRuntimeCodecError>,
) -> Result<(), UiRuntimeCodecError> {
    for node in data.nodes.values() {
        if let Some(instance) = &node.resource_instance {
            let asset = resolve(&instance.resource)?;
            for property in instance.properties.values() {
                if property.signature.qualified.owner_asset != asset {
                    return Err(UiRuntimeCodecError::new(
                        "properties",
                        "constructor endpoint does not belong to the exact UI resource",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn validate<R>(data: &UiRuntimeData<R>, budget: LayoutBudget) -> Result<(), UiRuntimeCodecError> {
    data.validate_structure(budget)?;
    crate::plot::validate_plot_bindings(&data.plot_curves, &data.nodes)
        .map_err(|e| UiRuntimeCodecError::new("plot_curves", e))?;
    crate::binding::validate_property_bindings(&data.property_bindings, &data.nodes)
        .map_err(|e| UiRuntimeCodecError::new("property_bindings", e))?;
    for node in data.nodes.values() {
        if node
            .resource_instance
            .as_ref()
            .is_some_and(|instance| !instance.properties.is_empty())
        {
            return Err(UiRuntimeCodecError::new(
                "properties",
                "published UI constructor values must use compiled instance binding plans",
            ));
        }
    }
    crate::validation::validate_composition_values(&data.nodes, &data.public_slots)?;
    Ok(())
}

struct BoundedWriter {
    bytes: Vec<u8>,
    limit: usize,
}
impl Write for BoundedWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other(
                "UI runtime encoded byte budget exceeded",
            ));
        }
        let required = self.bytes.len() + bytes.len();
        if required > self.bytes.capacity() {
            let capacity = self
                .bytes
                .capacity()
                .saturating_mul(2)
                .max(256)
                .max(required)
                .min(self.limit);
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(std::io::Error::other)?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn encode_runtime<R: Serialize>(
    data: &UiRuntimeData<R>,
    budget: LayoutBudget,
) -> Result<Vec<u8>, UiRuntimeCodecError> {
    validate(data, budget)?;
    let wire = RuntimeWireRef {
        plot_curves: &data.plot_curves,
        property_bindings: &data.property_bindings,
        schema_id: UI_RUNTIME_SCHEMA_ID,
        schema_version: UI_RUNTIME_SCHEMA_VERSION,
        root: data.root,
        nodes: &data.nodes,
        stylesheet: &data.stylesheet,
        public_slots: &data.public_slots,
    };
    let mut output = BoundedWriter {
        bytes: Vec::new(),
        limit: budget.max_bytes,
    };
    serde_json::to_writer(&mut output, &wire).map_err(codec)?;
    preflight(&output.bytes, budget)?;
    Ok(output.bytes)
}

pub fn decode_runtime<R: DeserializeOwned>(
    bytes: &[u8],
    budget: LayoutBudget,
) -> Result<UiRuntimeData<R>, UiRuntimeCodecError> {
    // Preflight walks streaming values and budgets/duplicates before allocating
    // the typed tree or invoking any host resource decoding logic.
    preflight(bytes, budget)?;
    let wire: RuntimeWire<R> = serde_json::from_slice(bytes).map_err(codec)?;
    if wire.schema_id != UI_RUNTIME_SCHEMA_ID || wire.schema_version != UI_RUNTIME_SCHEMA_VERSION {
        return Err(UiRuntimeCodecError::new(
            "format",
            "unsupported UI runtime schema identity or version",
        ));
    }
    let data = UiRuntimeData {
        plot_curves: wire.plot_curves,
        property_bindings: wire.property_bindings,
        root: wire.root,
        nodes: wire.nodes,
        stylesheet: wire.stylesheet,
        public_slots: wire.public_slots,
    };
    validate(&data, budget)?;
    Ok(data)
}

struct JsonBudget {
    text: usize,
    values: usize,
    limits: LayoutBudget,
    max_values: usize,
}
struct JsonSeed<'a> {
    state: &'a mut JsonBudget,
    depth: usize,
    limit: usize,
}
impl JsonSeed<'_> {
    fn count<E: serde::de::Error>(&mut self) -> Result<(), E> {
        if self.depth > 128 || self.state.values >= self.state.max_values {
            return Err(E::custom("UI runtime JSON structure budget exceeded"));
        }
        self.state.values += 1;
        Ok(())
    }
    fn text<E: serde::de::Error>(&mut self, value: &str) -> Result<(), E> {
        if value.len()
            > self
                .state
                .limits
                .max_text_bytes
                .saturating_sub(self.state.text)
        {
            return Err(E::custom("UI runtime total string budget exceeded"));
        }
        self.state.text += value.len();
        Ok(())
    }
}
impl<'de> DeserializeSeed<'de> for JsonSeed<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(mut self, d: D) -> Result<(), D::Error> {
        self.count()?;
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for JsonSeed<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded UI runtime JSON")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<(), E> {
        if v.is_finite() {
            Ok(())
        } else {
            Err(E::custom("UI runtime numbers must be finite"))
        }
    }
    fn visit_str<E: serde::de::Error>(mut self, value: &str) -> Result<(), E> {
        self.text(value)
    }
    fn visit_map<M: MapAccess<'de>>(mut self, mut map: M) -> Result<(), M::Error> {
        let mut keys = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            self.text(&key)?;
            if keys.len() >= self.limit {
                return Err(serde::de::Error::custom(
                    "UI runtime object entry budget exceeded",
                ));
            }
            if !keys.insert(key.clone()) {
                return Err(serde::de::Error::custom("duplicate UI runtime JSON key"));
            }
            let limit = match key.as_str() {
                "nodes" if self.depth == 0 => self.state.limits.max_nodes,
                "attributes" => self.state.limits.max_attributes_per_node,
                "public_slots" | "properties" => 256,
                "children" => self.state.limits.max_nodes,
                _ => self.state.limits.max_nodes.max(4096),
            };
            map.next_value_seed(JsonSeed {
                state: &mut *self.state,
                depth: self.depth + 1,
                limit,
            })?;
        }
        Ok(())
    }
    fn visit_seq<M: SeqAccess<'de>>(self, mut seq: M) -> Result<(), M::Error> {
        let mut count = 0usize;
        while let Some(()) = seq.next_element_seed(JsonSeed {
            state: &mut *self.state,
            depth: self.depth + 1,
            limit: self.limit,
        })? {
            count += 1;
            if count > self.limit {
                return Err(serde::de::Error::custom("UI runtime array budget exceeded"));
            }
        }
        Ok(())
    }
}
fn preflight(bytes: &[u8], limits: LayoutBudget) -> Result<(), UiRuntimeCodecError> {
    if bytes.len() > limits.max_bytes {
        return Err(UiRuntimeCodecError::new(
            "bytes",
            "UI runtime input byte budget exceeded",
        ));
    }
    let max_values = limits
        .max_nodes
        .saturating_mul(
            limits
                .max_attributes_per_node
                .saturating_mul(2)
                .saturating_add(64),
        )
        .max(512);
    let mut budget = JsonBudget {
        text: 0,
        values: 0,
        limits,
        max_values,
    };
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    JsonSeed {
        state: &mut budget,
        depth: 0,
        limit: 16,
    }
    .deserialize(&mut decoder)
    .map_err(codec)?;
    decoder.end().map_err(codec)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChildLink, RESOURCE_INSTANCE_TAG, StoredSlot, UiResourceInstance};
    use cell_id::{IdGenerator, IdGeneratorExt, SystemIdGenerator};
    use std::sync::atomic::{AtomicUsize, Ordering};
    fn fixture() -> UiRuntimeData<String> {
        let mut root = UiLayoutNode::new("OverlayPanel");
        let mut label = UiLayoutNode::new("Label");
        label.text = "发布后的中文界面".into();
        root.children.push(ChildLink {
            child: label.id,
            public_slot: None,
            slot: StoredSlot::grid(0, 0),
        });
        UiRuntimeData {
            root: root.id,
            nodes: BTreeMap::from([(root.id, root), (label.id, label)]),
            stylesheet: "Label { color: #fff; }".into(),
            public_slots: BTreeMap::new(),
            plot_curves: vec![],
            property_bindings: vec![],
        }
    }
    #[test]
    fn runtime_roundtrip_retains_ui_appearance_and_has_no_author_attachment() {
        let data = fixture();
        let bytes = encode_runtime(&data, Default::default()).unwrap();
        assert!(!std::str::from_utf8(&bytes).unwrap().contains("attachment"));
        let decoded: UiRuntimeData<String> = decode_runtime(&bytes, Default::default()).unwrap();
        assert_eq!(decoded, data);
        assert_eq!(encode_runtime(&decoded, Default::default()).unwrap(), bytes);
    }
    #[test]
    fn runtime_schema_rejects_unknown_duplicate_and_author_fields() {
        let bytes = encode_runtime(&fixture(), Default::default()).unwrap();
        let wire = std::str::from_utf8(&bytes).unwrap();
        for altered in [
            wire.replacen('{', "{\"schema_id\":\"cell.ui_runtime\",", 1),
            wire.replacen('{', "{\"attachment\":null,", 1),
            wire.replace("\"schema_version\":1", "\"schema_version\":2"),
            wire.replace("cell.ui_runtime", "cell.ui"),
            format!("{wire} null"),
        ] {
            assert_ne!(altered, wire);
            assert!(
                decode_runtime::<String>(altered.as_bytes(), Default::default()).is_err(),
                "{altered}"
            );
        }
    }
    #[test]
    fn wire_budgets_and_non_finite_values_fail_before_publication() {
        let data = fixture();
        let bytes = encode_runtime(&data, Default::default()).unwrap();
        for budget in [
            LayoutBudget {
                max_bytes: bytes.len() - 1,
                ..Default::default()
            },
            LayoutBudget {
                max_nodes: 1,
                ..Default::default()
            },
            LayoutBudget {
                max_text_bytes: 16,
                ..Default::default()
            },
            LayoutBudget {
                max_depth: 0,
                ..Default::default()
            },
        ] {
            assert!(encode_runtime(&data, budget).is_err());
            assert!(decode_runtime::<String>(&bytes, budget).is_err());
        }
        let mut bad = data;
        bad.nodes.get_mut(&bad.root).unwrap().children[0].slot = StoredSlot::Linear {
            item: Default::default(),
            grow: f32::NAN,
            cross_align: Default::default(),
        };
        assert!(encode_runtime(&bad, Default::default()).is_err());
    }
    #[test]
    fn every_resource_instance_is_validated_even_when_asset_repeats() {
        let mut data = fixture();
        for _ in 0..2 {
            let mut node = UiLayoutNode::new(RESOURCE_INSTANCE_TAG);
            node.resource_instance = Some(UiResourceInstance {
                instance: SystemIdGenerator.generate(),
                resource: "exact same asset/version".into(),
                properties: BTreeMap::new(),
            });
            data.nodes
                .get_mut(&data.root)
                .unwrap()
                .children
                .push(ChildLink {
                    child: node.id,
                    public_slot: None,
                    slot: StoredSlot::grid(0, 0),
                });
            data.nodes.insert(node.id, node);
        }
        let bytes = encode_runtime(&data, Default::default()).unwrap();
        let decoded: UiRuntimeData<String> = decode_runtime(&bytes, Default::default()).unwrap();
        let asset = SystemIdGenerator.next_raw();
        let mut count = 0;
        validate_runtime_references(&decoded, |_| {
            count += 1;
            Ok(asset)
        })
        .unwrap();
        assert_eq!(count, 2);
        assert!(
            validate_runtime_references(&decoded, |_| Err(UiRuntimeCodecError::new(
                "source",
                "exact version missing"
            )))
            .is_err()
        );
    }
    #[test]
    fn published_wire_rejects_author_constructor_cache_in_both_directions() {
        use blueprint_definition::{
            AuthorValue, DeclarationSource, InterfaceKind, PinType, PortDeclaration,
            PublicInterfaceSignature, QualifiedInterface,
        };
        let mut data = fixture();
        let asset = SystemIdGenerator.next_raw();
        let project = SystemIdGenerator.next_raw();
        let definition = SystemIdGenerator.generate();
        let export = SystemIdGenerator.generate();
        let mut node = UiLayoutNode::new(RESOURCE_INSTANCE_TAG);
        node.resource_instance = Some(UiResourceInstance {
            instance: SystemIdGenerator.generate(),
            resource: "exact asset/version".into(),
            properties: BTreeMap::from([(
                export,
                crate::UiConstructorProperty {
                    signature: PublicInterfaceSignature {
                        required_library_types: vec![],
                        required_import_types: vec![],
                        required_types: vec![],
                        declaration_source: Some(DeclarationSource {
                            project,
                            asset,
                            definition,
                            pinned_revision: Some(SystemIdGenerator.next_raw()),
                        }),
                        qualified: QualifiedInterface {
                            project,
                            owner_asset: asset,
                            definition,
                            export,
                        },
                        kind: InterfaceKind::Property,
                        inputs: vec![PortDeclaration {
                            id: SystemIdGenerator.generate(),
                            name: "value".into(),
                            data_type: PinType::Number,
                        }],
                        outputs: vec![PortDeclaration {
                            id: SystemIdGenerator.generate(),
                            name: "value".into(),
                            data_type: PinType::Number,
                        }],
                    },
                    value: AuthorValue::Number(11.0),
                },
            )]),
        });
        data.nodes
            .get_mut(&data.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: node.id,
                public_slot: None,
                slot: StoredSlot::grid(0, 0),
            });
        data.nodes.insert(node.id, node);
        // The author-side value and complete endpoint identity are valid. Only
        // the published wire disallows retaining this second initial-value form.
        crate::validation::validate_composition_values(&data.nodes, &data.public_slots).unwrap();
        validate_runtime_references(&data, |_| Ok(asset)).unwrap();
        assert!(validate_runtime_references(&data, |_| Ok(project)).is_err());
        let encoded_error = encode_runtime(&data, Default::default()).unwrap_err();
        assert_eq!(encoded_error.field, "properties");
        assert!(
            encoded_error
                .reason
                .contains("compiled instance binding plans")
        );
        // Bypass the encoder deliberately to model an externally supplied file.
        let bytes = serde_json::to_vec(&RuntimeWireRef {
            schema_id: UI_RUNTIME_SCHEMA_ID,
            schema_version: UI_RUNTIME_SCHEMA_VERSION,
            root: data.root,
            nodes: &data.nodes,
            stylesheet: &data.stylesheet,
            public_slots: &data.public_slots,
            plot_curves: &data.plot_curves,
            property_bindings: &data.property_bindings,
        })
        .unwrap();
        let decoded_error = decode_runtime::<String>(&bytes, Default::default()).unwrap_err();
        assert_eq!(decoded_error, encoded_error);
    }
    #[test]
    fn streaming_preflight_rejects_node_overflow_before_reference_decoding() {
        static DECODED: AtomicUsize = AtomicUsize::new(0);
        struct Spy;
        impl<'de> Deserialize<'de> for Spy {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let _ = String::deserialize(d)?;
                DECODED.fetch_add(1, Ordering::SeqCst);
                Ok(Spy)
            }
        }
        let mut data = fixture();
        let mut node = UiLayoutNode::new(RESOURCE_INSTANCE_TAG);
        node.resource_instance = Some(UiResourceInstance {
            instance: SystemIdGenerator.generate(),
            resource: "source".into(),
            properties: BTreeMap::new(),
        });
        data.nodes
            .get_mut(&data.root)
            .unwrap()
            .children
            .push(ChildLink {
                child: node.id,
                public_slot: None,
                slot: StoredSlot::grid(0, 0),
            });
        data.nodes.insert(node.id, node);
        let bytes = encode_runtime(&data, Default::default()).unwrap();
        assert!(
            decode_runtime::<Spy>(
                &bytes,
                LayoutBudget {
                    max_nodes: 1,
                    ..Default::default()
                }
            )
            .is_err()
        );
        assert_eq!(DECODED.load(Ordering::SeqCst), 0);
    }
}
