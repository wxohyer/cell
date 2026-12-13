//! Only declarations from the active, revision-qualified canvas can become search or drop targets.
use super::*;
use crate::{author_members::DeclarationContext, member_variables::MemberKey};
use blueprint_editor::PinType;

#[derive(Clone, Debug, PartialEq)]
pub(in super::super) struct VariableChoice {
    pub template: NodeTemplate,
    pub reference: SemanticRef,
    pub caption: String,
    pub data_type: PinType,
}

impl State {
    pub(in super::super) fn variable_choices(
        &self,
        query: &str,
        wire: Option<(PinDirection, PinType)>,
        only: Option<&SemanticRef>,
    ) -> Vec<VariableChoice> {
        let Some(metadata) = self.qualified_inspector_metadata() else {
            return vec![];
        };
        let definition = metadata.definition.as_ref();
        let GraphTarget::Definition {
            graph,
            definition: owner,
        } = metadata.context.graph;
        if owner != definition.id || !self.variable_access_allowed(metadata.context) {
            return vec![];
        }
        let context = DeclarationContext::from_graph(metadata.context, owner);
        let locals = definition
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .into_iter()
            .flat_map(|g| &g.locals)
            .map(|v| (MemberKey::Local(graph, v.id), &v.name, v.data_type));
        let instances = definition
            .variables
            .iter()
            .map(|v| (MemberKey::Instance(v.id), &v.name, v.data_type));
        let mut results = Vec::new();
        let limit = if only.is_some() {
            1
        } else if query.is_empty() {
            4
        } else {
            32
        };
        for (key, name, ty) in locals.chain(instances) {
            let local = matches!(key, MemberKey::Local(..));
            let scope = if local { "局部" } else { "实例" };
            for get in [true, false] {
                if let Some((direction, source)) = wire {
                    if source == PinType::Flow || get != (direction == PinDirection::Input) {
                        continue;
                    }
                    let (to, from) = if get { (source, ty) } else { (ty, source) };
                    if !definition.pin_types_compatible(to, from) {
                        continue;
                    }
                }
                let (template, verb) = match (local, get) {
                    (false, true) => (NodeTemplate::GetVariable, "Get"),
                    (false, false) => (NodeTemplate::SetVariable, "Set"),
                    (true, true) => (NodeTemplate::GetLocal, "Get"),
                    (true, false) => (NodeTemplate::SetLocal, "Set"),
                };
                let caption = format!("{verb} {name} · {scope} · {}", ty.label());
                if !query.is_empty() {
                    let tokens = format!(
                        "{caption} {} {}",
                        template.title(),
                        if local { "local" } else { "instance" }
                    )
                    .to_lowercase();
                    if !query.split_whitespace().all(|word| tokens.contains(word)) {
                        continue;
                    }
                }
                let reference = key.reference(context);
                if only.is_some_and(|expected| *expected != reference) {
                    continue;
                }
                results.push(VariableChoice {
                    template,
                    reference,
                    caption,
                    data_type: ty,
                });
                if results.len() == limit {
                    return results;
                }
            }
        }
        results
    }
}
