//! UI 布局文档复制与身份/资源重映射，以及 JSON/语义值双向转换。

use super::*;

pub(in super::super::super) fn duplicate_with_identities(
    adapter: &UiProjectAdapter,
    destination: AssetId,
    bytes: &[u8],
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<Vec<u8>, ProjectCommandError> {
    duplicate_with_sources(adapter, destination, bytes, identities, None)
}
pub(in super::super::super) fn duplicate_with_sources(
    adapter: &UiProjectAdapter,
    destination: AssetId,
    bytes: &[u8],
    identities: &cell_project::ProjectDocumentIdentityMap,
    sources: Option<&cell_project::ProjectDomainDescriptors>,
) -> Result<Vec<u8>, ProjectCommandError> {
    let mut document = adapter.decode_layout(bytes)?;
    let ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
    let mapping: BTreeMap<NodeId, NodeId> = document
        .nodes
        .keys()
        .map(|id| (*id, cell_ui::copied_node_id(destination.into_raw(), *id)))
        .collect();
    if let Some(attachment) = document.attachment.take() {
        use blueprint_definition::BehaviorSource;
        let curve_namespace = match &attachment.source {
            BehaviorSource::Inline { .. } => Some(destination.into_raw()),
            BehaviorSource::Shared { resource, .. } => identities
                .assets
                .get(&resource.asset)
                .map(|asset| asset.into_raw()),
        };
        let slot_id = blueprint_definition::copied_behavior_identity(
            destination.into_raw(),
            "slot",
            attachment.slot_id,
        );
        let (source, slot) = match attachment.source {
            BehaviorSource::Inline { definition } => {
                let map = blueprint_definition::BehaviorIdentityMap::for_namespace(
                    destination.into_raw(),
                    &definition,
                )
                .map_err(adapter_error)?;
                let remapped = blueprint_editor::behavior::remap_embedded_behavior_with_sources(
                    &blueprint_definition::EmbeddedBehavior {
                        definition: *definition,
                        slot: attachment.slot,
                    },
                    &map,
                    identities,
                    |r| remap_resource(r, identities),
                    |t| {
                        Ok(crate::behavior::UiBehaviorTarget::Widget {
                            node: *mapping
                                .get(&t.node())
                                .ok_or_else(|| invalid("UI attachment target outside owner"))?,
                        })
                    },
                )?;
                (
                    BehaviorSource::Inline {
                        definition: Box::new(remapped.definition),
                    },
                    remapped.slot,
                )
            }
            BehaviorSource::Shared {
                resource,
                definition,
            } => {
                let original = blueprint_definition::BehaviorAttachment {
                    slot_id: attachment.slot_id,
                    source: BehaviorSource::Shared {
                        resource,
                        definition,
                    },
                    slot: attachment.slot,
                };
                let remapped = if let Some(sources) = sources {
                    let source =
                        blueprint_editor::attachment_resolution::resolve_attachment_definition(
                            &original,
                            sources,
                            Clone::clone,
                        )?;
                    blueprint_editor::attachment_resolution::remap_shared_attachment_with_definition(&original,&source.definition,destination.into_raw(),identities,|r|r.asset,|r|remap_resource(r,identities),|t|Ok(crate::behavior::UiBehaviorTarget::Widget {node:*mapping.get(&t.node()).ok_or_else(||invalid("UI attachment target outside owner"))?}))?
                } else {
                    blueprint_editor::attachment_resolution::remap_shared_attachment(
                        &original,
                        destination.into_raw(),
                        identities,
                        |r| r.asset,
                        |r| remap_resource(r, identities),
                        |t| {
                            Ok(crate::behavior::UiBehaviorTarget::Widget {
                                node: *mapping
                                    .get(&t.node())
                                    .ok_or_else(|| invalid("UI attachment target outside owner"))?,
                            })
                        },
                    )?
                };
                (remapped.source, remapped.slot)
            }
        };
        document.attachment = Some(blueprint_definition::BehaviorAttachment {
            slot_id,
            source,
            slot,
        });
        for curve in &mut document.plot_curves {
            curve.id = ids.derive(format!("ui/copy/plot-series/{}", curve.id));
            curve.target = *mapping
                .get(&curve.target)
                .ok_or_else(|| invalid("Plot target outside copied owner"))?;
            curve.behavior_slot = slot_id;
            if let Some(namespace) = curve_namespace {
                use blueprint_definition::copied_behavior_identity as remap;
                curve.definition = remap(namespace, "definition", curve.definition);
                curve.function = remap(namespace, "export", curve.function);
                curve.x = remap(namespace, "port", curve.x);
                curve.y = remap(namespace, "port", curve.y);
                curve.valid = curve.valid.map(|id| remap(namespace, "port", id));
                curve.parameters = curve
                    .parameters
                    .iter()
                    .map(|(port, variable)| {
                        (
                            remap(namespace, "port", *port),
                            remap(namespace, "variable", *variable),
                        )
                    })
                    .collect();
            }
        }
    }
    let slot_mapping: BTreeMap<_, _> = document
        .public_slots
        .keys()
        .map(|id| (*id, ids.derive(format!("ui/copy/public-slot/{id}"))))
        .collect();
    document.public_slots = document
        .public_slots
        .into_values()
        .map(|mut slot| {
            slot.id = slot_mapping[&slot.id];
            slot.target = mapping[&slot.target];
            (slot.id, slot)
        })
        .collect();
    document.root = mapping[&document.root];
    document.nodes = document
        .nodes
        .into_values()
        .map(|mut node| {
            node.id = mapping[&node.id];
            for link in &mut node.children {
                link.child = mapping[&link.child];
            }
            if let Some(instance) = &mut node.resource_instance {
                let original_reference = instance.resource.clone();
                let original = instance.resource.asset;
                let destination_asset = identities.assets.get(&original).copied();
                instance.instance = ids.derive(format!("ui/copy/instance/{}", instance.instance));
                instance.resource = remap_resource(&instance.resource, identities)?;
                let mut properties = BTreeMap::new();
                for (_, mut property) in std::mem::take(&mut instance.properties) {
                    let old_signature = property.signature.clone();
                    if old_signature.declaration_source.is_none() {
                        return Err(invalid(
                            "constructor copy lacks declaration-source identity proof",
                        ));
                    }
                    let declaration = old_signature.declaration_source.unwrap();
                    if let (Some(sources), Some(destination_source)) = (
                        sources,
                        identities.assets.get(&AssetId::from_raw(declaration.asset)),
                    ) {
                        let body = if let Some(pin) = original_reference.pinned_revision {
                            sources.get(original, Some(pin)).map(|d| d.bytes.as_ref())
                        } else {
                            sources.get_author(original).map(|d| d.bytes.as_ref())
                        }
                        .ok_or_else(|| {
                            invalid("constructor exact endpoint source proof missing")
                        })?;
                        let project = sources
                            .project()
                            .ok_or_else(|| invalid("constructor copy source Project missing"))?;
                        let (definition, origin) =
                            blueprint_editor::public_interface::resolve_endpoint_definition(
                                body,
                                project.into_raw(),
                                original,
                                sources,
                            )?
                            .map_err(|_| invalid("constructor source closure is incomplete"))?;
                        if definition.id != declaration.definition
                            || origin.asset != declaration.asset
                        {
                            return Err(invalid(
                                "constructor declaration proof differs from actual source",
                            ));
                        }
                        blueprint_editor::attachment_resolution::remap_literal_with_sources(
                            &mut property.value,
                            &definition,
                            destination_source.into_raw(),
                            identities,
                        )?;
                    } else {
                        blueprint_editor::public_interface::remap_public_value(
                            &mut property.value,
                            &old_signature,
                            identities,
                        )?;
                    }
                    blueprint_editor::public_interface::remap_public_signature(
                        &mut property.signature,
                        identities,
                    )?;
                    properties.insert(property.signature.qualified.export, property);
                }
                instance.properties = properties;
                if let Some(destination) = destination_asset {
                    let target_ids = cell_id::NamespacedIdGenerator::new(*destination.as_raw());
                    for link in &mut node.children {
                        if let Some(slot) = link.public_slot {
                            link.public_slot =
                                Some(target_ids.derive(format!("ui/copy/public-slot/{slot}")));
                        }
                    }
                }
            }
            Ok((node.id, node))
        })
        .collect::<Result<_, ProjectCommandError>>()?;
    adapter.encode_layout(&document)
}
pub(super) fn remap_resource(
    reference: &crate::behavior::UiBehaviorResource,
    identities: &cell_project::ProjectDocumentIdentityMap,
) -> Result<crate::behavior::UiBehaviorResource, ProjectCommandError> {
    let remapped = identities.remap(cell_project::ImportAssetIdentity {
        asset: reference.asset,
        revision: reference.pinned_revision,
    })?;
    Ok(crate::behavior::UiBehaviorResource {
        asset: remapped.asset,
        pinned_revision: remapped.revision,
        expected_kind: reference.expected_kind.clone(),
    })
}

// JSON field names are encoded as list pairs when they are arbitrary user keys.
// Typed Slot fields themselves use valid semantic identifiers and retain their shape.
pub(in super::super::super) fn json_semantic(
    value: serde_json::Value,
) -> Result<SemanticValue, ProjectCommandError> {
    use serde_json::Value;
    Ok(match value {
        Value::Null => SemanticValue::Null,
        Value::Bool(v) => SemanticValue::Bool(v),
        Value::Number(v) => match v.as_i64() {
            Some(value) => SemanticValue::Integer(value),
            None => SemanticValue::Number(v.as_f64().ok_or_else(|| invalid("invalid number"))?),
        },
        Value::String(v) => SemanticValue::Text(v),
        Value::Array(v) => {
            SemanticValue::List(v.into_iter().map(json_semantic).collect::<Result<_, _>>()?)
        }
        Value::Object(v) => SemanticValue::List(
            v.into_iter()
                .map(|(k, v)| {
                    Ok(SemanticValue::List(vec![
                        SemanticValue::Text(k),
                        json_semantic(v)?,
                    ]))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        ),
    })
}
pub(in super::super::super) fn typed_semantic(
    value: serde_json::Value,
) -> Result<SemanticValue, ProjectCommandError> {
    match value {
        serde_json::Value::Number(ref value) if value.is_i64() => Ok(SemanticValue::Integer(
            value.as_i64().expect("integer number"),
        )),
        serde_json::Value::Object(v)
            if v.keys()
                .any(|key| SemanticName::new(format!("ui.{key}")).is_err()) =>
        {
            let entries = v
                .into_iter()
                .map(|(key, value)| {
                    Ok(SemanticValue::Object(BTreeMap::from([
                        (name("ui.key"), SemanticValue::Text(key)),
                        (name("ui.value"), typed_semantic(value)?),
                    ])))
                })
                .collect::<Result<Vec<_>, ProjectCommandError>>()?;
            Ok(SemanticValue::Object(BTreeMap::from([(
                name("ui.map_entries"),
                SemanticValue::List(entries),
            )])))
        }
        serde_json::Value::Object(v) => Ok(SemanticValue::Object(
            v.into_iter()
                .map(|(k, v)| {
                    Ok((
                        SemanticName::new(format!("ui.{k}")).map_err(adapter_error)?,
                        typed_semantic(v)?,
                    ))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        )),
        serde_json::Value::Array(v) => Ok(SemanticValue::List(
            v.into_iter()
                .map(typed_semantic)
                .collect::<Result<_, _>>()?,
        )),
        v => json_semantic(v),
    }
}
pub(in super::super::super) fn semantic_json(
    value: &SemanticValue,
) -> Result<serde_json::Value, ProjectCommandError> {
    if let SemanticValue::Object(fields) = value
        && let Some(SemanticValue::List(entries)) = fields.get(&name("ui.map_entries"))
    {
        if fields.len() != 1 || entries.len() > 4096 {
            return Err(invalid(
                "typed map entries exceed budget or include unknown fields",
            ));
        }
        let mut object = serde_json::Map::new();
        for entry in entries {
            let SemanticValue::Object(fields) = entry else {
                return Err(invalid("typed map entry must be an object"));
            };
            let Some(SemanticValue::Text(key)) = fields.get(&name("ui.key")) else {
                return Err(invalid("typed map key must be text"));
            };
            if fields.len() != 2 || key.len() > 1024 {
                return Err(invalid("typed map entry fields invalid"));
            }
            let value = fields
                .get(&name("ui.value"))
                .ok_or_else(|| invalid("typed map value missing"))?;
            if object.insert(key.clone(), semantic_json(value)?).is_some() {
                return Err(invalid("duplicate typed map key"));
            }
        }
        return Ok(serde_json::Value::Object(object));
    }
    Ok(match value {
        SemanticValue::Null => serde_json::Value::Null,
        SemanticValue::Bool(v) => (*v).into(),
        SemanticValue::Text(v) => v.clone().into(),
        SemanticValue::Integer(v) => (*v).into(),
        SemanticValue::Number(v) => serde_json::Number::from_f64(*v)
            .ok_or_else(|| invalid("nonfinite Slot number"))?
            .into(),
        SemanticValue::List(v) => {
            serde_json::Value::Array(v.iter().map(semantic_json).collect::<Result<_, _>>()?)
        }
        SemanticValue::Object(v) => serde_json::Value::Object(
            v.iter()
                .map(|(k, v)| {
                    Ok((
                        k.as_str()
                            .strip_prefix("ui.")
                            .ok_or_else(|| invalid("Slot object keys must use the ui. namespace"))?
                            .to_owned(),
                        semantic_json(v)?,
                    ))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        ),
        _ => return Err(invalid("Slot cannot contain references or opaque values")),
    })
}

pub(super) fn readonly_property(key: &str, value: SemanticValue) -> (SemanticName, SemanticProperty) {
    let (key, mut property) = property(key, value);
    property.mutable = false;
    (key, property)
}
