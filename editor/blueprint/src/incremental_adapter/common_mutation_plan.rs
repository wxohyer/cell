//! 一次已付prepare中的公共字段计划。它不拥有会话、作品正文或历史，
//! 不存入pending registry，生成的仍是现NodeDelta字段codec。
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommonField {
    Title,
    Enabled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommonFieldContract {
    pub(super) field: CommonField,
}
impl CommonFieldContract {
    /// NodeData公共字段协议；同一字段对所有真实节点使用同一规则。
    /// 声明拥有的endpoint限制继续由原领域准入验证，不选择存储算法。
    pub(super) fn from_request(
        request: &SemanticActionRequest,
    ) -> Result<Option<Self>, ProjectCommandError> {
        if request.operation.as_str() != "blueprint.property_set" {
            return Ok(None);
        }
        let property = crate::project_adapter::argument(request, "blueprint.property_name")?;
        let SemanticValue::Text(property) = property else {
            return Err(invalid("property name must be text"));
        };
        Ok(match property.as_str() {
            "blueprint.title" => Some(Self {
                field: CommonField::Title,
            }),
            "blueprint.enabled" => Some(Self {
                field: CommonField::Enabled,
            }),
            _ => None,
        })
    }
}
pub(super) struct MutationPlan {
    asset: AssetId,
    target: SemanticRef,
    author_revision: u64,
    edit: FieldDelta,
    unchanged: bool,
}
impl MutationPlan {
    /// 仅prepare在Core已经锁定A之后调用；Borrowed request在计划中冻结为
    /// typed字段值，没有全图、副本Definition或新出生身份。
    pub(super) fn prepare(
        asset: AssetId,
        author_revision: u64,
        request: &SemanticActionRequest,
        author: &NodeData,
        contract: CommonFieldContract,
    ) -> Result<Self, ProjectCommandError> {
        if request.expected_revision != Some(author_revision) || request.dry_run {
            return Err(invalid("common field source revision/dry-run differs"));
        }
        let (owner, _, node) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("complete common-field node target required"))?;
        if owner != asset.into_raw() || node != author.id {
            return Err(invalid("common-field author identity differs"));
        }
        let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
        let (edit, unchanged) = match (contract.field, value) {
            (CommonField::Title, SemanticValue::Text(after)) => (
                FieldDelta::Title {
                    before: author.title.clone(),
                    after: after.clone(),
                },
                author.title == *after,
            ),
            (CommonField::Enabled, SemanticValue::Bool(after)) => (
                FieldDelta::Enabled {
                    before: author.enabled,
                    after: *after,
                },
                author.enabled == *after,
            ),
            (CommonField::Title, _) => return Err(invalid("value must be text")),
            (CommonField::Enabled, _) => return Err(invalid("value must be boolean")),
        };
        Ok(Self {
            asset,
            target: request.target.clone(),
            author_revision,
            edit,
            unchanged,
        })
    }
    pub(super) fn unchanged(&self) -> bool {
        self.unchanged
    }
    pub(super) fn next_revision(&self) -> Result<u64, ProjectCommandError> {
        if self.unchanged {
            Ok(self.author_revision)
        } else {
            self.author_revision
                .checked_add(1)
                .ok_or_else(|| invalid("author revision exhausted"))
        }
    }
    pub(super) fn into_delta(self) -> NodeDelta {
        NodeDelta {
            schema_version: 1,
            asset: self.asset,
            target: self.target,
            edit: self.edit,
        }
    }
}

impl Working {
    /// Shared NodeData fields preserve signature, bindings and every Pin. The
    /// original apply validator still checks complete identity and endpoint rules.
    #[cfg(test)]
    pub(super) fn prepare_common_field(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_common_field_capture(asset, revision, request, None)
    }
    pub(super) fn prepare_common_field_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        let Some(contract) = CommonFieldContract::from_request(request)? else {
            return Ok(None);
        };
        if !self.indexed_definition() {
            return Ok(None);
        }
        if !node_budget::common_fields_fit(self, request, json_len(request) as u64)? {
            return Ok(None);
        }
        let (key, before) = self.image(&request.target)?;
        let plan = MutationPlan::prepare(asset, revision, request, &before.node, contract)?;
        let unchanged = plan.unchanged();
        let _next_revision = plan.next_revision()?;
        let delta = plan.into_delta();
        if json_len(&delta) > MAX_DELTA_BYTES {
            return Ok(None);
        }
        let applied = self.apply(&delta, false)?;
        let (_, after) = applied.image(&request.target)?;
        let mut diff = SemanticDiff::default();
        let mut reverse_diff = SemanticDiff::default();
        if unchanged {
            let proof = serde_json::json!({"property_noop":{"revision":revision,"request":request,"delta":delta}});
            if json_len(&proof) > MAX_DELTA_BYTES {
                return Ok(None);
            }
            return Ok(Some(ProjectDomainDeltaResult {
                delta: proof,
                diff,
                reverse_diff,
            }));
        }
        let (field, old, new) = match &delta.edit {
            FieldDelta::Title { before, after } => {
                ("behavior.node_title", json(before)?, json(after)?)
            }
            FieldDelta::Enabled { before, after } => {
                ("behavior.node_enabled", json(before)?, json(after)?)
            }
            _ => unreachable!("public field plan"),
        };
        let witness = |before, after| SemanticChange::PropertyChanged {
            target: request.target.clone(),
            property: name(field),
            before: Some(SemanticValue::Text(
                serde_json::to_string(&before).expect("typed field"),
            )),
            after: Some(SemanticValue::Text(
                serde_json::to_string(&after).expect("typed field"),
            )),
        };
        diff.changes.push(witness(old.clone(), new.clone()));
        reverse_diff.changes.push(witness(new, old));
        match contract.field {
            CommonField::Title => {
                let old = self.common_row(key.0, &before)?;
                let new = applied.common_row(key.0, &after)?;
                diff.changes.push(SemanticChange::NodeUpdated {
                    before: Box::new(old.clone()),
                    after: Box::new(new.clone()),
                });
                reverse_diff.changes.push(SemanticChange::NodeUpdated {
                    before: Box::new(new),
                    after: Box::new(old),
                });
            }
            CommonField::Enabled => {
                let change = |target, before, after| SemanticChange::NodeEnabledChanged {
                    target,
                    before,
                    after,
                };
                diff.changes.push(change(
                    request.target.clone(),
                    before.node.enabled,
                    after.node.enabled,
                ));
                reverse_diff.changes.push(change(
                    request.target.clone(),
                    after.node.enabled,
                    before.node.enabled,
                ));
                let property = |before, after| SemanticChange::PropertyChanged {
                    target: request.target.clone(),
                    property: name("blueprint.enabled"),
                    before: Some(SemanticValue::Bool(before)),
                    after: Some(SemanticValue::Bool(after)),
                };
                diff.changes
                    .push(property(before.node.enabled, after.node.enabled));
                reverse_diff
                    .changes
                    .push(property(after.node.enabled, before.node.enabled));
                let graph = GraphTarget::Definition {
                    definition: self.base.document.definition().id,
                    graph: key.0,
                };
                let mut pins = before
                    .node
                    .pins
                    .iter()
                    .map(|pin| {
                        crate::pin_semantic_ref(asset.into_raw(), graph, before.node.id, *pin)
                    })
                    .collect::<Vec<_>>();
                pins.sort_unstable();
                for pin in pins {
                    diff.changes
                        .push(change(pin.clone(), before.node.enabled, after.node.enabled));
                    reverse_diff
                        .changes
                        .push(change(pin, after.node.enabled, before.node.enabled));
                }
            }
        }
        if json_len(&diff) + json_len(&reverse_diff) > MAX_DIFF_BYTES {
            return Ok(None);
        }
        capture_definition_candidate(candidate, applied);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
}
