//! Persisted, versioned links from UI series to ordinary Blueprint functions.
//! These values carry identities and display metadata, never callable handles or code.
use crate::UiNodeId;
use blueprint_definition::{
    BehaviorSlotId, BlueprintDefinition, DefinitionId, ExportId, FunctionPurity, InterfaceKind,
    PinType, PortId, VariableId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

cell_id::define_id!(pub struct PlotSeriesId("plotseries"));
pub const PLOT_BINDING_VERSION: u32 = 1;

/// Authorized read projection for the source picker; contains no function graph,
/// defaults or mutable author state. A command always revalidates the real source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlotFunctionCatalog {
    pub target: UiNodeId,
    pub behavior_slot: BehaviorSlotId,
    pub definition: DefinitionId,
    pub functions: Vec<blueprint_definition::InterfaceDeclaration>,
    pub variables: Vec<PlotParameterVariable>,
    pub declaration_source: Option<blueprint_definition::DeclarationSource>,
    pub source_author_revision: Option<u64>,
    pub source_hash: Option<[u8; 32]>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlotParameterVariable {
    pub id: VariableId,
    pub name: String,
}
impl PlotFunctionCatalog {
    pub fn from_definition(
        target: UiNodeId,
        behavior_slot: BehaviorSlotId,
        definition: &BlueprintDefinition,
        declaration_source: Option<blueprint_definition::DeclarationSource>,
    ) -> Result<Self, String> {
        let functions = numeric_function_candidates(definition)
            .cloned()
            .collect::<Vec<_>>();
        let variables = definition
            .variables
            .iter()
            .filter(|v| v.data_type == PinType::Number)
            .map(|v| PlotParameterVariable {
                id: v.id,
                name: v.name.clone(),
            })
            .collect::<Vec<_>>();
        if functions.len() > 128 || variables.len() > 1024 {
            return Err("Plot function catalog exceeds picker budget".into());
        }
        Ok(Self {
            target,
            behavior_slot,
            definition: definition.id,
            functions,
            variables,
            declaration_source,
            source_author_revision: None,
            source_hash: None,
        })
    }
    pub fn validate_curve(&self, curve: &PlotCurveBinding) -> Result<(), String> {
        if curve.target != self.target
            || curve.behavior_slot != self.behavior_slot
            || curve.definition != self.definition
        {
            return Err("Plot catalog context has changed".into());
        }
        curve.validate_signature(
            self.definition,
            &self.functions,
            self.variables.iter().map(|v| v.id),
        )
    }
}

pub fn numeric_function_candidates(
    definition: &BlueprintDefinition,
) -> impl Iterator<Item = &blueprint_definition::InterfaceDeclaration> {
    definition.interfaces.iter().filter(|f| {
        f.kind == InterfaceKind::Function
            && f.purity == FunctionPurity::Pure
            && f.graph.is_some()
            && !f.inputs.is_empty()
            && f.inputs.len() <= 32
            && f.inputs.iter().all(|p| p.data_type == PinType::Number)
            && (1..=2).contains(&f.outputs.len())
            && f.outputs
                .iter()
                .filter(|p| p.data_type == PinType::Number)
                .count()
                == 1
            && f.outputs
                .iter()
                .all(|p| matches!(p.data_type, PinType::Number | PinType::Boolean))
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlotCurveBinding {
    pub version: u32,
    pub id: PlotSeriesId,
    pub target: UiNodeId,
    pub behavior_slot: BehaviorSlotId,
    pub definition: DefinitionId,
    pub function: ExportId,
    pub x: PortId,
    pub y: PortId,
    pub valid: Option<PortId>,
    #[serde(deserialize_with = "crate::resource::unique_map")]
    pub parameters: BTreeMap<PortId, VariableId>,
    pub label: String,
    pub color: [f32; 4],
    pub domain: Option<[f64; 2]>,
}
impl PlotCurveBinding {
    pub fn validate_values(&self) -> Result<(), String> {
        if self.version != PLOT_BINDING_VERSION
            || self.label.len() > 256
            || self.parameters.len() > 32
            || self
                .color
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || self.domain.is_some_and(|r| {
                !r.iter().all(|v| v.is_finite() && v.abs() <= 1e150)
                    || r[0] >= r[1]
                    || r[1] - r[0] < 1e-12
            })
        {
            return Err("unsupported Plot binding version, style, domain or budget".into());
        }
        Ok(())
    }
    /// Author signatures are checked before persistence. Runtime qualification also
    /// checks the whole compiled call closure and the exact prepared code source.
    pub fn validate_definition(&self, definition: &BlueprintDefinition) -> Result<(), String> {
        self.validate_signature(
            definition.id,
            &definition.interfaces,
            definition
                .variables
                .iter()
                .filter(|v| v.data_type == PinType::Number)
                .map(|v| v.id),
        )
    }
    fn validate_signature(
        &self,
        definition: DefinitionId,
        functions: &[blueprint_definition::InterfaceDeclaration],
        variables: impl Iterator<Item = VariableId>,
    ) -> Result<(), String> {
        self.validate_values()?;
        if self.definition != definition {
            return Err("Plot definition identity mismatch".into());
        }
        let f = functions
            .iter()
            .find(|f| f.id == self.function)
            .ok_or("Plot function no longer exists")?;
        if f.kind != InterfaceKind::Function
            || f.purity != FunctionPurity::Pure
            || f.graph.is_none()
            || f.inputs.len() > 32
            || f.inputs.iter().any(|p| p.data_type != PinType::Number)
            || !f.inputs.iter().any(|p| p.id == self.x)
            || !f
                .outputs
                .iter()
                .any(|p| p.id == self.y && p.data_type == PinType::Number)
            || f.outputs.len() != 1 + usize::from(self.valid.is_some())
            || self.valid.is_some_and(|valid| {
                !f.outputs
                    .iter()
                    .any(|p| p.id == valid && p.data_type == PinType::Boolean)
            })
        {
            return Err(
                "Plot requires a Pure Number function with y and optional valid outputs".into(),
            );
        }
        let inputs = f
            .inputs
            .iter()
            .filter(|p| p.id != self.x)
            .map(|p| p.id)
            .collect::<BTreeSet<_>>();
        let variables = variables.collect::<BTreeSet<_>>();
        if inputs != self.parameters.keys().copied().collect()
            || self.parameters.values().any(|id| !variables.contains(id))
        {
            return Err(
                "Plot parameters must map every extra Number input to a Number variable".into(),
            );
        }
        Ok(())
    }
}

pub fn validate_plot_bindings<R>(
    bindings: &[PlotCurveBinding],
    nodes: &BTreeMap<UiNodeId, crate::UiLayoutNode<R>>,
) -> Result<(), String> {
    if bindings.len() > 128 {
        return Err("Plot binding budget exceeded".into());
    }
    let mut ids = BTreeSet::new();
    let mut counts = BTreeMap::<UiNodeId, usize>::new();
    for binding in bindings {
        binding.validate_values()?;
        if !ids.insert(binding.id)
            || !nodes
                .get(&binding.target)
                .is_some_and(|n| n.tag == "Plot" && n.resource_instance.is_none())
        {
            return Err("Plot series identity is repeated or target is not a local Plot".into());
        }
        let count = counts.entry(binding.target).or_default();
        *count += 1;
        if *count > 4 {
            return Err("Plot supports at most four series".into());
        }
    }
    Ok(())
}
