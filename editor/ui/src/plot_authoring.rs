//! Pure Inspector draft helpers. Only the completed command changes author data.
use crate::{UiNodeId, layout_document::LayoutDocument};
pub use blueprint_definition::{
    BlueprintDefinition, ExportId, FunctionPurity, InterfaceKind, PinType, PortId, VariableId,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
pub use cell_ui::plot::{
    PLOT_BINDING_VERSION, PendingPlotCurve, PlotCurveBinding, PlotFunctionCatalog, PlotSeriesId,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct PlotBindingDraft {
    pub target: UiNodeId,
    pub function: ExportId,
    pub x: PortId,
    pub y: PortId,
    pub valid: Option<PortId>,
    pub parameters: BTreeMap<PortId, VariableId>,
}
impl PlotBindingDraft {
    pub fn finish(
        &self,
        document: &LayoutDocument,
        definition: &BlueprintDefinition,
    ) -> Result<PlotCurveBinding, String> {
        let attachment = document.attachment.as_ref().ok_or("请先添加 UI 行为")?;
        let catalog = PlotFunctionCatalog::from_definition(
            self.target,
            attachment.slot_id,
            definition,
            None,
        )?;
        self.finish_catalog(&catalog)
    }
    pub fn finish_catalog(
        &self,
        catalog: &PlotFunctionCatalog,
    ) -> Result<PlotCurveBinding, String> {
        self.with_series(catalog, SystemIdGenerator.generate())
    }
    /// Inspector confirmation deliberately emits no persistent identity.
    pub fn creation(&self, catalog: &PlotFunctionCatalog) -> Result<PendingPlotCurve, String> {
        self.with_series(catalog, ())
    }
    fn with_series<I>(
        &self,
        catalog: &PlotFunctionCatalog,
        id: I,
    ) -> Result<PlotCurveBinding<I>, String> {
        let function = catalog
            .functions
            .iter()
            .find(|f| f.id == self.function)
            .ok_or("函数已变化")?;
        let curve = PlotCurveBinding {
            version: PLOT_BINDING_VERSION,
            id,
            target: self.target,
            behavior_slot: catalog.behavior_slot,
            definition: catalog.definition,
            function: function.id,
            x: self.x,
            y: self.y,
            valid: self.valid,
            parameters: self.parameters.clone(),
            label: function.name.clone(),
            color: [0.22, 0.52, 0.96, 1.],
            domain: None,
            stroke_width: None,
            line_style: Default::default(),
        };
        catalog.validate_curve(&curve)?;
        Ok(curve)
    }
}
/// Candidate discovery only; the draft explicitly selects stable x/y/valid roles.
pub fn numeric_candidates(
    definition: &BlueprintDefinition,
) -> Vec<&blueprint_definition::InterfaceDeclaration> {
    cell_ui::plot::numeric_function_candidates(definition).collect()
}

pub(crate) fn enrich_catalog(
    snapshot: &mut cell_semantics::SemanticSnapshot,
    asset: db::AssetId,
    document: &LayoutDocument,
    definition: &BlueprintDefinition,
    source: Option<blueprint_definition::DeclarationSource>,
    source_author_revision: Option<u64>,
    source_hash: Option<[u8; 32]>,
) -> Result<(), cell_project::ProjectCommandError> {
    let Some(attachment) = &document.attachment else {
        return Ok(());
    };
    for node in document.nodes.values().filter(|n| n.tag == "Plot") {
        let mut catalog =
            PlotFunctionCatalog::from_definition(node.id, attachment.slot_id, definition, source)
                .map_err(|e| {
                cell_project::ProjectCommandError::new(
                    cell_project::ProjectErrorCode::BudgetExceeded,
                    e,
                )
            })?;
        catalog.source_author_revision = source_author_revision;
        catalog.source_hash = source_hash;
        if let Some(projected) = snapshot
            .nodes
            .iter_mut()
            .find(|n| n.reference == crate::UiProjectAdapter::widget_reference(asset, node.id))
        {
            projected.properties.insert(
                "ui.plot_function_catalog".parse().unwrap(),
                cell_semantics::SemanticProperty {
                    value: crate::project_adapter::query_projection_value(
                        serde_json::to_value(catalog).map_err(|e| {
                            cell_project::ProjectCommandError::new(
                                cell_project::ProjectErrorCode::InvalidRequest,
                                e.to_string(),
                            )
                        })?,
                    )?,
                    mutable: false,
                    sensitive: false,
                },
            );
        }
    }
    Ok(())
}
