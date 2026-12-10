//! Host capability reporting, domain view projection, and archive delivery authorization.
use super::*;

pub(super) fn observation_asset(state: &Value) -> Option<db::AssetId> {
    serde_json::from_value(state.get("active_view")?.get("asset")?.clone()).ok()
}

pub(super) fn host_capabilities(ctx: &HostContext<'_>) -> Value {
    let mut capabilities = capabilities();
    let effective = ctx.session.as_ref().map_or_else(
        || json!({"availability":"no_project","normal_project_ready":false}),
        |session| {
            SourceLease::capture(session.clone(), ctx.session_generation)
                .and_then(|source| query_effective_capabilities(&source, None))
                .map(|core| {
                    crate::automation::agent_discovery::effective_capabilities(core, |operation| {
                        (ctx.authorize)(operation, &[])
                    })
                })
                .unwrap_or_else(|error| {
                    json!({
                        "availability":"unavailable",
                        "normal_project_ready":false,
                        "error":error,
                        "static_protocol_is_not_support":true,
                    })
                })
        },
    );
    capabilities["supported_prepare_commands"] =
        json!(crate::automation::agent_discovery::supported_prepare_commands(&effective));
    capabilities["normal_project_ready"] = effective["normal_project_ready"].clone();
    capabilities["effective_authoring"] = effective;
    capabilities["authoring_admission"] = json!({
        "author_write":format!("{:?}",ctx.admission.author_write),
        "save_history":format!("{:?}",ctx.admission.save_history),
        "observation_only":true,
    });
    if ctx.state["host_kind"] == "headless_session" && ctx.state["runtime"]["enabled"] == true {
        capabilities["headless_runtime"] = ctx.state["runtime"].clone();
    }
    capabilities["strict_author_context"] = json!(true);
    capabilities["checked_request_method"] = json!("checked");
    capabilities["optional_checked_runtime"] = json!(["run.start", "run.test_ui"]);
    capabilities["author_context_fields"] = json!([
        "host_startup",
        "session_generation",
        "project",
        "published_revision",
        "author_cursor"
    ]);
    capabilities["operation_grants"] = json!(
        crate::automation::lifecycle_protocol::inputs()
            .into_iter()
            .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            .chain(
                crate::automation::breakpoint_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                crate::automation::schema::runtime_inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                crate::automation::editor_ui_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                crate::automation::import_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                crate::automation::model_preview_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .chain(
                crate::automation::screenshot_protocol::inputs()
                    .into_iter()
                    .map(|(name, ..)| (name.to_owned(), (ctx.authorize)(name, &[])))
            )
            .collect::<std::collections::BTreeMap<_, _>>()
    );
    let write_granted = (ctx.authorize)("command.apply", &[]);
    let has_supported_authoring = capabilities["effective_authoring"]["commands"]
        .as_array()
        .is_some_and(|commands| commands.iter().any(|command| command["supported"] == true));
    capabilities["write_granted"] = json!(write_granted);
    capabilities["write_enabled"] = json!(write_granted && has_supported_authoring);
    capabilities["write_enabled_semantics"] = json!(
        "at least one current Core producer is supported; not normal-project readiness or parameter admission"
    );
    capabilities["operation_grants"]["command.cancel"] =
        json!((ctx.authorize)("command.cancel", &[]));
    capabilities["operation_grants"]["project.folders_source"] =
        json!((ctx.authorize)("project.folders_source", &[]));
    capabilities["operation_grants"]["project.resource_archive_source"] =
        json!((ctx.authorize)("project.resource_archive_source", &[]));
    capabilities["operation_grants"]["project.asset_paths_source"] =
        json!((ctx.authorize)("project.asset_paths_source", &[]));
    capabilities["prepared_cancellation"] = json!({
        "operation":"command.cancel",
        "ordinary_author_candidates_only":true,
        "requires_current_author_cursor":false,
        "applied_commands_undo":false,
        "original_prepare_receipt_retained":true,
    });
    capabilities["saved_publication"] = json!({
        "validate": (ctx.authorize)("publication.validate_saved", &[]),
        "publish": (ctx.authorize)("publication.publish_saved", &[]),
        "checked_context_required": true,
        "source": "saved_published",
        "profiles": ["native.raster", "web.raster"],
        "output_bytes_in_wire": false,
        "output_default": "no_clobber",
    });
    capabilities["session_lifecycle"] = json!({
        "status": (ctx.authorize)("session.status", &[]),
        "save_settings": (ctx.authorize)("project.save_settings", &[])
            && capabilities["effective_authoring"]["commands"].as_array().is_some_and(|commands|
                commands.iter().any(|command| command["tag"] == "save_settings" && command["supported"] == true)),
        "discard_all": (ctx.authorize)("session.discard", &[]),
        "recovery_candidates": (ctx.authorize)("recovery.candidates", &[]),
        "recovery_restore": (ctx.authorize)("recovery.restore", &[]),
        "recovery_reconcile_original": (ctx.authorize)("recovery.reconcile", &[]),
        "close": ctx.state["host_kind"] == "headless_session" && (ctx.authorize)("session.close", &[]),
        "reconciliation_uses_original_context": true,
    });
    capabilities
}

/// 原完整查询结果交付前再核当前known-owner权限；绝不将删去未授权行的集合宣称完整。
pub(super) fn archive_delivery_assets(value: &Value) -> Result<Vec<db::AssetId>, BridgeError> {
    let invalid = || BridgeError::new("internal", "invalid complete resource archive result");
    let entries = value["entries"].as_array().ok_or_else(invalid)?;
    let mut assets = std::collections::BTreeSet::new();
    for entry in entries {
        for row in entry["assets"].as_array().ok_or_else(invalid)? {
            let asset = serde_json::from_value::<db::AssetId>(row["asset"].clone())
                .map_err(|_| invalid())?;
            if assets.len() >= 2048 && !assets.contains(&asset) {
                return Err(BridgeError::new(
                    "budget_exceeded",
                    "archive delivery owner bound",
                ));
            }
            assets.insert(asset);
        }
    }
    Ok(assets.into_iter().collect())
}

pub(super) fn authorize_archive_delivery(
    source: &SourceLease,
    value: &Value,
) -> Result<(), BridgeError> {
    let assets = archive_delivery_assets(value)?;
    source
        .session
        .authorize_resource_archive_asset_views(source.project, &assets, source.published_revision)
        .map_err(BridgeError::from)
}

pub(super) fn query_effective_capabilities(
    source: &SourceLease,
    asset: Option<db::AssetId>,
) -> Result<cell_project::ProjectEffectiveCapabilities, BridgeError> {
    source.check_state()?;
    let expected_cursor = source.author_cursor.ok_or_else(|| {
        BridgeError::unsupported("effective authoring capabilities require an author cursor")
    })?;
    let result = pollster::block_on(source.session.query_effective_capabilities(
        cell_project::ProjectEffectiveCapabilitiesQuery {
            project: source.project,
            expected_revision: source.published_revision,
            expected_cursor,
            asset,
            create_kinds: Vec::new(),
        },
    ))
    .map_err(BridgeError::from)?;
    source.check_state()?;
    if result.project != source.project
        || result.revision != source.published_revision
        || result.cursor != expected_cursor
        || result.asset != asset
    {
        return Err(BridgeError::new(
            "instance_changed",
            "provider returned foreign effective authoring capabilities",
        ));
    }
    Ok(result)
}

pub(super) fn with_core_domain_capabilities(
    mut value: Value,
    source: &SourceLease,
    asset: db::AssetId,
) -> Value {
    // worker只取得Core快照；交付点持有当前Host grant，统一投影后才公开支持状态。
    value["core_effective_authoring"] = match query_effective_capabilities(source, Some(asset)) {
        Ok(core) => json!({"availability":"available","capabilities":core}),
        Err(error) => json!({
            "availability":"unavailable",
            "normal_project_ready":false,
            "error":error,
            "static_schema_is_not_support":true,
        }),
    };
    value
}

pub(super) fn with_host_domain_capabilities(mut value: Value, ctx: &HostContext<'_>) -> Reply {
    let Some(metadata) = value
        .as_object_mut()
        .and_then(|object| object.remove("core_effective_authoring"))
    else {
        return Ok(value);
    };
    value["effective_authoring"] = if metadata["availability"] == "available" {
        let core = serde_json::from_value::<cell_project::ProjectEffectiveCapabilities>(
            metadata["capabilities"].clone(),
        )
        .map_err(|error| {
            BridgeError::new(
                "internal",
                format!("invalid Core capability completion: {error}"),
            )
        })?;
        crate::automation::agent_discovery::effective_capabilities(core, |operation| {
            (ctx.authorize)(operation, &[])
        })
    } else {
        metadata
    };
    Ok(value)
}

pub(super) fn bridge_domain_view(mut view: cell_project::ProjectDomainView) -> Value {
    // This is a narrower capability projection, not a second domain implementation.
    view.schema.operations.retain(|operation| {
        !operation
            .action
            .operation
            .as_str()
            .starts_with("ui.binding")
    });
    for node in &mut view.snapshot.nodes {
        node.affordances
            .retain(|action| !action.operation.as_str().starts_with("ui.binding"));
    }
    serde_json::to_value(view).unwrap()
}
