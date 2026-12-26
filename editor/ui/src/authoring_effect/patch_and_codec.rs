//! UI 编排效果补丁编解码、校验、差异计算与 UiOwningWorking 编排方法实现。

use super::*;

#[cfg(test)]
pub(super) fn diff_records(
    a: &Value,
    b: &Value,
    path: &mut Vec<Segment>,
    out: &mut Vec<Patch>,
) -> Result<(), ProjectCommandError> {
    if path.len() > MAX_PATH_DEPTH || out.len() > MAX_PATCHES {
        return Err(budget("UI authoring record patch budget"));
    }
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
            for key in keys {
                path.push(Segment::Key(key.clone()));
                match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => diff_records(a, b, path, out)?,
                    (a, b) => out.push(Patch {
                        path: path.clone(),
                        before: Record::from(a),
                        after: Record::from(b),
                    }),
                }
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if matches!(path.as_slice(), [Segment::Key(key)] if key == "nodes") {
                if a.len() == b.len()
                    && a.iter().zip(b).try_fold(true, |equal, (a, b)| {
                        Ok::<_, ProjectCommandError>(equal && same(a, b)?)
                    })?
                {
                    return Ok(());
                }
                let old = node_records(a)?;
                let new = node_records(b)?;
                let keys: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
                for id in keys {
                    path.push(Segment::Node(id));
                    match (old.get(&id), new.get(&id)) {
                        (Some(a), Some(b)) => diff_records(a, b, path, out)?,
                        (a, b) => out.push(Patch {
                            path: path.clone(),
                            before: Record::from(a.copied()),
                            after: Record::from(b.copied()),
                        }),
                    }
                    path.pop();
                }
                if out.len() > MAX_PATCHES {
                    return Err(budget("UI authoring patch count"));
                }
                return Ok(());
            }
            let n = a.len().min(b.len());
            for i in 0..n {
                path.push(Segment::Index(i.try_into().map_err(invalid)?));
                diff_records(&a[i], &b[i], path, out)?;
                path.pop();
            }
            for i in (n..a.len()).rev() {
                path.push(Segment::Index(i.try_into().map_err(invalid)?));
                out.push(Patch {
                    path: path.clone(),
                    before: Record::from(Some(&a[i])),
                    after: Record::Missing,
                });
                path.pop();
            }
            for (i, value) in b.iter().enumerate().skip(n) {
                path.push(Segment::Index(i.try_into().map_err(invalid)?));
                out.push(Patch {
                    path: path.clone(),
                    before: Record::Missing,
                    after: Record::from(Some(value)),
                });
                path.pop();
            }
        }
        _ => {
            if !same(a, b)? {
                out.push(Patch {
                    path: path.clone(),
                    before: Record::from(Some(a)),
                    after: Record::from(Some(b)),
                });
            }
        }
    }
    if out.len() > MAX_PATCHES {
        return Err(budget("UI authoring patch count"));
    }
    Ok(())
}
#[cfg(test)]
pub(super) fn validate_patch(p: &Patch) -> Result<(), ProjectCommandError> {
    if p.path.is_empty()
        || p.path.len() > MAX_PATH_DEPTH
        || p.before.value().is_none() && p.after.value().is_none()
    {
        return Err(invalid("UI authoring patch path/absence differs"));
    }
    let Some(Segment::Key(root)) = p.path.first() else {
        return Err(invalid("UI authoring root field missing"));
    };
    if !matches!(
        root.as_str(),
        "attachment" | "plot_curves" | "property_bindings" | "stylesheet" | "nodes"
    ) {
        return Err(invalid(
            "UI authoring patch escapes its owned record families",
        ));
    }
    if p.path.len() == 1 && root == "attachment" && p.before.value().is_some_and(|v| !v.is_null()) {
        return Err(invalid(
            "existing UI attachment cannot be replaced as one record",
        ));
    }
    if p.path.len() == 1
        && matches!(root.as_str(), "plot_curves" | "property_bindings")
        && p.before.value().is_some()
        && p.after.value().is_some()
    {
        return Err(invalid(
            "existing Plot or binding list cannot be replaced as one record",
        ));
    }
    if p.path.len() == 1 && root == "nodes" {
        return Err(invalid("UI authoring cannot replace the node array"));
    }
    if root == "nodes" {
        let Some(Segment::Node(id)) = p.path.get(1) else {
            return Err(invalid(
                "UI node records require a complete stable NodeId path",
            ));
        };
        if p.path
            .get(2)
            .is_some_and(|s| matches!(s, Segment::Key(key) if key == "id"))
        {
            return Err(invalid("UI node identity is immutable"));
        }
        if p.path.len() == 2 {
            for value in [p.before.value(), p.after.value()].into_iter().flatten() {
                if node_record_id(value)? != *id {
                    return Err(invalid("UI node record identity differs from its path"));
                }
            }
        }
    }
    if p.path.iter().enumerate().any(|(index, segment)| {
        matches!(segment, Segment::Node(_)) && (root != "nodes" || index != 1)
    }) {
        return Err(invalid("UI NodeId segment escapes the root node records"));
    }
    for s in &p.path {
        if matches!(s,Segment::Key(k) if k.is_empty()||k.len()>256) {
            return Err(invalid("UI authoring patch key budget"));
        }
    }
    if let (Some(a), Some(b)) = (p.before.value(), p.after.value()) {
        if same(a, b)? {
            return Err(invalid("unchanged UI authoring patch"));
        }
        if matches!(a, Value::Object(_) | Value::Array(_))
            && matches!(b, Value::Object(_) | Value::Array(_))
        {
            return Err(invalid(
                "existing compound author records require local field patches",
            ));
        }
    }
    Ok(())
}
#[cfg(test)]
pub(super) fn node_record_id(value: &Value) -> Result<UiNodeId, ProjectCommandError> {
    value
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("UI node record has no typed identity"))?
        .parse()
        .map_err(invalid)
}
#[cfg(test)]
pub(super) fn node_records(values: &[Value]) -> Result<BTreeMap<UiNodeId, &Value>, ProjectCommandError> {
    let mut indexed = BTreeMap::new();
    let mut previous = None;
    for value in values {
        let id = node_record_id(value)?;
        if previous.is_some_and(|old| old >= id) {
            return Err(invalid("UI node records require unique canonical ID order"));
        }
        previous = Some(id);
        indexed.insert(id, value);
    }
    Ok(indexed)
}
#[cfg(test)]
pub(super) fn node_record_position(
    values: &[Value],
    id: UiNodeId,
) -> Result<Result<usize, usize>, ProjectCommandError> {
    let mut failure = None;
    let position = values.binary_search_by(|value| match node_record_id(value) {
        Ok(found) => found.cmp(&id),
        Err(error) => {
            failure = Some(error);
            std::cmp::Ordering::Equal
        }
    });
    failure.map_or(Ok(position), Err)
}
#[cfg(test)]
pub(super) fn apply_patch(root: &mut Value, p: &Patch, reverse: bool) -> Result<(), ProjectCommandError> {
    let (before, after) = if reverse {
        (p.after.value(), p.before.value())
    } else {
        (p.before.value(), p.after.value())
    };
    let mut parent = root;
    for segment in &p.path[..p.path.len() - 1] {
        parent = match segment {
            Segment::Child(_)
            | Segment::Series(_)
            | Segment::PropertyBinding(_)
            | Segment::Blueprint(_) => {
                return Err(invalid("stable placement requires tree reducer"));
            }
            Segment::Key(k) => parent.as_object_mut().and_then(|v| v.get_mut(k)),
            Segment::Index(i) => parent.as_array_mut().and_then(|v| v.get_mut(*i as usize)),
            Segment::Node(id) => {
                let a = parent
                    .as_array_mut()
                    .ok_or_else(|| invalid("UI node path requires its node records"))?;
                let index = node_record_position(a, *id)?
                    .map_err(|_| invalid("UI node path identity is absent"))?;
                a.get_mut(index)
            }
        }
        .ok_or_else(|| invalid("UI authoring patch parent differs"))?;
    }
    match p.path.last().expect("validated path") {
        Segment::Child(_)
        | Segment::Series(_)
        | Segment::PropertyBinding(_)
        | Segment::Blueprint(_) => {
            return Err(invalid("stable placement requires tree reducer"));
        }
        Segment::Key(k) => {
            let map = parent
                .as_object_mut()
                .ok_or_else(|| invalid("UI authoring patch object differs"))?;
            match (map.get(k), before) {
                (None, None) => {}
                (Some(a), Some(b)) if same(a, b)? => {}
                _ => return Err(invalid("UI authoring exact previous record differs")),
            }
            if let Some(value) = after {
                map.insert(k.clone(), value.clone());
            } else {
                map.remove(k);
            }
        }
        Segment::Index(i) => {
            let a = parent
                .as_array_mut()
                .ok_or_else(|| invalid("UI authoring patch array differs"))?;
            let i = *i as usize;
            if let Some(expected) = before {
                if !a
                    .get(i)
                    .map(|v| same(v, expected))
                    .transpose()?
                    .unwrap_or(false)
                {
                    return Err(invalid("UI authoring exact previous row differs"));
                }
                if let Some(value) = after {
                    a[i] = value.clone();
                } else {
                    a.remove(i);
                }
            } else {
                if i > a.len() {
                    return Err(invalid("UI authoring inserted row position differs"));
                }
                a.insert(i, after.expect("validated absence").clone());
            }
        }
        Segment::Node(id) => {
            let a = parent
                .as_array_mut()
                .ok_or_else(|| invalid("UI node record parent differs"))?;
            match (node_record_position(a, *id)?, before, after) {
                (Ok(index), Some(old), new) if same(&a[index], old)? => match new {
                    Some(value) => {
                        a[index] = value.clone();
                    }
                    None => {
                        a.remove(index);
                    }
                },
                (Err(index), None, Some(value)) => {
                    a.insert(index, value.clone());
                }
                _ => {
                    return Err(invalid(
                        "UI node record exact identity/previous value differs",
                    ));
                }
            }
        }
    }
    Ok(())
}
pub(super) fn check_wire_size<T: Serialize>(
    value: &T,
    limit: usize,
    label: &str,
) -> Result<(), ProjectCommandError> {
    struct Bound(usize);
    impl std::io::Write for Bound {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(b.len())
                .ok_or_else(|| std::io::Error::other("record limit"))?;
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Bound(limit), value).map_err(|_| budget(label))
}
impl AuthoringEffect {
    fn take_definition_delta(&mut self) -> Option<Value> {
        if let current_plan::Mutation::Behavior {
            edit: current_behavior::BehaviorEdit::Definition { delta, .. },
        } = &mut self.plan
        {
            Some(std::mem::take(delta))
        } else {
            None
        }
    }
    fn into_wire(mut self) -> Result<Value, ProjectCommandError> {
        let child = self.take_definition_delta();
        let mut value = serde_json::to_value(self).map_err(invalid)?;
        if let Some(child) = child {
            *value
                .get_mut("plan")
                .and_then(|p| p.get_mut("edit"))
                .and_then(|e| e.get_mut("delta"))
                .ok_or_else(|| invalid("missing UI Definition field"))? = child;
        }
        Ok(value)
    }
}
/// The typed child payload is an opaque serde_json::Value, whose decode cannot
/// add default fields. Compare every other typed field to its original encoding.
pub(super) fn same_envelope(
    actual: &Value,
    expected: &Value,
    opaque: &[&str],
) -> Result<bool, ProjectCommandError> {
    let Some((field, rest)) = opaque.split_first() else {
        return Ok(true);
    };
    let (Some(left), Some(right)) = (actual.as_object(), expected.as_object()) else {
        return Ok(false);
    };
    if left.len() != right.len() {
        return Ok(false);
    }
    for (key, value) in left {
        let Some(other) = right.get(key) else {
            return Ok(false);
        };
        if !(if key == *field {
            same_envelope(value, other, rest)?
        } else {
            same(value, other)?
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(super) fn decode_normalized(
    asset: AssetId,
    value: &Value,
) -> Result<AuthoringEffect, ProjectCommandError> {
    checked_raw_request(value)?;
    check_wire_size(
        value,
        MAX_STRUCTURE_EFFECT_BYTES,
        "UI authoring effect exceeds 4 MiB",
    )?;
    let mut e = AuthoringEffect::deserialize(value).map_err(invalid)?;
    let child = e.take_definition_delta();
    let echo = serde_json::to_value(&e).map_err(invalid)?;
    let valid = if let Some(child) = child {
        if let current_plan::Mutation::Behavior {
            edit: current_behavior::BehaviorEdit::Definition { delta, .. },
        } = &mut e.plan
        {
            *delta = child;
        }
        same_envelope(&echo, value, &["plan", "edit", "delta"])?
    } else {
        same(&echo, value)?
    };
    if !valid {
        return Err(invalid(
            "UI authoring effect requires complete canonical object fields",
        ));
    }
    if e.plan.persistent_arity() > MAX_PATCHES {
        return Err(budget("UI edit record count exceeds profile"));
    }
    if e.schema_id != UI_AUTHORING_EFFECT_SCHEMA
        || e.schema_version != 1
        || e.asset != asset
        || e.birth.asset != asset
        || !handles(e.request.operation.as_str())
        || e.request.expected_revision != Some(e.revision)
        || e.request.dry_run
    {
        return Err(invalid("UI authoring effect source/header differs"));
    }
    Ok(e)
}
pub(super) fn decode(asset: AssetId, value: &Value) -> Result<AuthoringEffect, ProjectCommandError> {
    let effect = decode_normalized(asset, value)?;
    if let current_plan::Mutation::Behavior { edit } = &effect.plan {
        edit.shape(asset, &effect.request, &effect.birth)?;
    }
    effect
        .plan
        .validate_shape(effect.request.operation.as_str())?;
    Ok(effect)
}
pub(in super::super) fn validate_persisted(asset: AssetId, value: &Value) -> Result<(), ProjectCommandError> {
    let e = decode(asset, value)?;
    record_work(|stats| stats.authoring_persisted_decodes += 1);
    if e.plan.is_empty() {
        return Err(invalid("UI authoring no-op cannot persist"));
    }
    Ok(())
}
pub(super) fn validate_local_stylesheet(css: &str) -> Result<(), ProjectCommandError> {
    // Match EUI's non-nested comment stripping before examining declaration
    // names. Comments cannot hide a resource/binding field or url/import token.
    let mut clean = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(begin) = rest.find("/*") {
        clean.push_str(&rest[..begin]);
        let after = &rest[begin + 2..];
        let end = after
            .find("*/")
            .ok_or_else(|| invalid("unterminated stylesheet comment"))?;
        rest = &after[end + 2..];
    }
    clean.push_str(rest);
    let lower = clean.to_ascii_lowercase();
    if lower.contains("url(") || lower.contains("@import") {
        return Err(invalid("stylesheet sources require a resource transaction"));
    }
    let mut tail = lower.as_str();
    while let Some(open) = tail.find('{') {
        let block = &tail[open + 1..];
        let end = block
            .find('}')
            .ok_or_else(|| invalid("incomplete stylesheet block"))?;
        for declaration in block[..end].split(';') {
            let Some((key, _)) = declaration.split_once(':') else {
                continue;
            };
            let key = key.trim();
            if key.starts_with("bind")
                || key.starts_with("command")
                || key.starts_with("source")
                || (key.starts_with("on") && key != "on-color")
                || matches!(
                    key,
                    "src" | "resource" | "asset" | "file" | "path" | "id" | "font-file"
                )
            {
                return Err(invalid(
                    "stylesheet cannot install identity, binding or source declarations",
                ));
            }
        }
        tail = &block[end + 1..];
    }
    Ok(())
}
pub(in super::super) fn record_diff(
    asset: AssetId,
    patches: &[Patch],
) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
    if patches.len() > MAX_PATCHES {
        return Err(budget("UI Diff record count exceeds profile"));
    }
    let mut forward = SemanticDiff::default();
    let mut reverse = SemanticDiff::default();
    static AUTHORING_RECORD_NAME: std::sync::OnceLock<cell_semantics::SemanticName> =
        std::sync::OnceLock::new();
    let record_name = AUTHORING_RECORD_NAME.get_or_init(|| {
        "ui.authoring_record"
            .parse()
            .expect("static semantic name must be valid")
    });
    for p in patches {
        let path = serde_json::to_vec(&p.path).map_err(invalid)?;
        let target = cell_semantics::SemanticRef::document_path(
            record_name.clone(),
            asset.into_raw(),
            cell_semantics::SemanticPath::new(format!(
                "ui/authoring-records/{}",
                db::BlobId::for_bytes(&path).hex()
            ))
            .map_err(invalid)?,
        );
        #[derive(Serialize)]
        struct Witness<'a> {
            path: &'a [Segment],
            record: &'a Record,
        }
        let witness = |record: &Record| {
            serde_json::to_string(&Witness {
                path: &p.path,
                record,
            })
            .map(SemanticValue::Text)
            .map_err(invalid)
        };
        let old = witness(&p.before)?;
        let new = witness(&p.after)?;
        forward
            .changes
            .push(cell_semantics::SemanticChange::PropertyChanged {
                target: target.clone(),
                property: record_name.clone(),
                before: Some(old.clone()),
                after: Some(new.clone()),
            });
        reverse
            .changes
            .push(cell_semantics::SemanticChange::PropertyChanged {
                target,
                property: record_name.clone(),
                before: Some(new),
                after: Some(old),
            });
    }
    reverse.changes.reverse();
    Ok((forward, reverse))
}
pub(in super::super) fn property_records(
    batch: &PropertyBatch,
) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
    let key = |field: &str| Segment::Key(field.into());
    let mut changes = Vec::with_capacity(batch.edits.len());
    for edit in &batch.edits {
        if edit.before == edit.after {
            continue;
        }
        let id = effect::node_ref(batch.asset, &edit.target)?;
        let mut path = vec![key("nodes"), Segment::Node(id)];
        match edit.property.as_str() {
            "name" | "visible" => path.push(key(&edit.property)),
            "text" => path.extend([key("content"), key("text")]),
            property if property.starts_with("attribute.") => {
                path.extend([key("content"), key("attributes"), key(&property[10..])])
            }
            _ => return Err(invalid("unknown property record path")),
        }
        let record = |value: &SemanticValue| -> Result<Record, ProjectCommandError> {
            Ok(match value {
                SemanticValue::Null if edit.property.starts_with("attribute.") => Record::Missing,
                SemanticValue::Text(text) => Record::Present {
                    value: Value::String(text.clone()),
                },
                SemanticValue::Bool(b) => Record::Present {
                    value: Value::Bool(*b),
                },
                _ => return Err(invalid("unexpected UI property value")),
            })
        };
        changes.push(Patch {
            path,
            before: record(&edit.before)?,
            after: record(&edit.after)?,
        });
    }
    record_diff(batch.asset, &changes)
}
impl UiOwningWorking {
    pub(in super::super) fn prepare_authoring(
        &self,
        asset: AssetId,
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
        context: Option<&ProjectDomainPrepareContext>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !handles(request.operation.as_str()) {
            return Ok(None);
        }
        if asset != self.asset || request.expected_revision != Some(revision) || request.dry_run {
            return Err(invalid(
                "UI authoring requires exact owner and current revision",
            ));
        }
        let context = context.ok_or_else(|| {
            invalid("confirmed UI authoring requires the original Project command/source cursor")
        })?;
        if context.asset() != asset {
            return Err(invalid("UI authoring Project context owner differs"));
        }
        let extent = blueprint_editor::behavior::graph_actions::validate_request_extent(request)?;
        record_work(|stats| stats.authoring_prepares += 1);
        let birth = Birth::from_context(context);
        let mut after = None;
        let cap =
            if request.operation.as_str() == blueprint_editor::behavior::graph_actions::OPERATION {
                let a = self
                    .attachment
                    .as_ref()
                    .ok_or_else(|| invalid("sequence requires an attachment"))?;
                Some(sequence_final_prepare(self, a, request, extent)?)
            } else {
                None
            };
        let plan = current_plan::Mutation::prepare(self, request, &birth, &mut after)?;
        if matches!(after, Some(current_behavior::PreparedChild::VerifiedNoop)) {
            // Its ephemeral child proof has no persistent record identity.
            // Only the UI's own request/source-bound witness may escape.
            return self.confirm_authoring_noop(revision, request).map(Some);
        }
        let candidate = plan.apply(self, false, after, ApplyPhase::Prepare(cap))?;
        let (diff, reverse_diff) = plan.diff(self, &candidate)?;
        let effect = AuthoringEffect {
            schema_id: UI_AUTHORING_EFFECT_SCHEMA.into(),
            schema_version: 1,
            asset,
            revision,
            request: request.clone(),
            request_bytes: u32::try_from(extent)
                .map_err(|_| budget("UI request extent overflow"))?,
            birth,
            plan,
        };
        check_wire_size(
            &(&diff, &reverse_diff),
            MAX_STRUCTURE_DIFF_BYTES,
            "UI authoring paired Diff exceeds 8 MiB",
        )?;
        if effect.plan.persistent_arity() > MAX_PATCHES {
            return Err(budget("UI authoring record count exceeds profile"));
        }
        effect
            .plan
            .validate_shape(effect.request.operation.as_str())?;
        if let current_plan::Mutation::Behavior { edit } = &effect.plan {
            edit.shape(asset, &effect.request, &effect.birth)?;
        }
        let value = effect.into_wire()?;
        check_wire_size(
            &value,
            MAX_STRUCTURE_EFFECT_BYTES,
            "UI authoring effect exceeds 4 MiB",
        )?;
        if diff.changes.is_empty() {
            if !reverse_diff.changes.is_empty() {
                return Err(invalid("unchanged authoring records have nonempty Diff"));
            }
            return self.confirm_authoring_noop(revision, request).map(Some);
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: value,
            diff,
            reverse_diff,
        }))
    }
    fn confirm_authoring_noop(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainDeltaResult, ProjectCommandError> {
        let proof = serde_json::json!({
            "schema_id": UI_AUTHORING_NOOP_SCHEMA, "schema_version": 1,
            "asset": self.asset, "revision": revision, "request_id": request.request_id
        });
        *self
            .authoring_noop
            .lock()
            .map_err(|_| invalid("UI authoring no-op witness unavailable"))? =
            Some(AuthoringNoopWitness {
                revision,
                request: request_bytes(request)?,
                proof: proof.clone(),
            });
        Ok(ProjectDomainDeltaResult {
            delta: proof,
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        })
    }
    pub(in super::super) fn check_authoring_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &cell_semantics::SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if prepared.delta.get("schema_id").and_then(Value::as_str) != Some(UI_AUTHORING_NOOP_SCHEMA)
        {
            return Ok(false);
        }
        let witness = self
            .authoring_noop
            .lock()
            .map_err(|_| invalid("UI authoring no-op witness unavailable"))?;
        let Some(w) = witness.as_ref() else {
            return Ok(false);
        };
        Ok(asset == self.asset
            && revision == w.revision
            && w.request == request_bytes(request)?
            && same(&w.proof, &prepared.delta)?
            && prepared.diff.changes.is_empty()
            && prepared.reverse_diff.changes.is_empty())
    }
    pub(in super::super) fn transition_authoring(
        &self,
        value: &Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let effect = decode(self.asset, value)?;
        let plan = &effect.plan;
        if plan.is_empty() {
            return Err(invalid("empty mutation cannot enter history"));
        }
        // Capture on the actual direction's input before applying the inverse.
        let window = plan.sequence_window(self, &effect.request, reverse)?;
        let cap = if let Some(delta) = value
            .field_path("/plan/edit/delta")
            .filter(|delta| delta.get("definition_sequence").is_some())
        {
            let a = self
                .attachment
                .as_ref()
                .ok_or_else(|| invalid("sequence requires an attachment"))?;
            let slot = value
                .field_path("/plan/edit/slot_effect")
                .filter(|s| !s.is_null());
            Some(sequence_final_transition(self, a, delta, slot, reverse)?)
        } else {
            None
        };
        let phase = ApplyPhase::Transition(cap);
        let next = if reverse {
            let restored = plan.apply(self, true, None, phase)?;
            let _ = plan.verify_cause(&restored, &effect.request, &effect.birth, window)?;
            restored
        } else {
            let candidate = plan.verify_cause(self, &effect.request, &effect.birth, window)?;
            plan.apply(self, false, candidate, phase)?
        };
        record_work(|stats| stats.authoring_transitions += 1);
        Ok(Arc::new(next))
    }
}
