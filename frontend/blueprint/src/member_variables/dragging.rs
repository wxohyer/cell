//! Row drag input adapter for author instance variables.

use std::{cell::RefCell, collections::BTreeMap, mem, rc::Rc, sync::Arc};

use blueprint_editor::{BlueprintDefinition, VariableDeclaration, VariableId};
use eui::{DeclarativeUi, TreeGrid, TreeGridRowDragHandler, TreeGridRowId, UiModifiers, WidgetId};
use math::Vec2;

use crate::{
    author_members::DeclarationContext,
    blueprint_actions::{BlueprintVariableDrop, BlueprintVariableDropMode},
    blueprint_availability::NODE_CREATE,
    blueprint_surface::CanvasGeometry,
};

use super::{MemberVariablesAuthor, variable_ref};

#[derive(Default)]
pub(super) struct DragSource {
    geometry: Option<CanvasGeometry>,
    bound: Option<CanvasGeometry>,
    drops: Rc<RefCell<Vec<BlueprintVariableDrop>>>,
}

impl DragSource {
    pub(super) fn set_geometry(&mut self, geometry: Option<CanvasGeometry>) -> bool {
        if self.geometry == geometry {
            return false;
        }
        self.geometry = geometry;
        true
    }

    pub(super) fn take_drops(&mut self) -> Vec<BlueprintVariableDrop> {
        mem::take(&mut *self.drops.borrow_mut())
    }

    pub(super) fn retire(&mut self, ui: &mut DeclarativeUi, grid: WidgetId) {
        if self.bound.take().is_some() {
            self.drops.borrow_mut().clear();
            install_handler(ui, grid, None);
        }
    }

    pub(super) fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        grid: WidgetId,
        author: Option<&MemberVariablesAuthor>,
        visible: &Rc<BTreeMap<TreeGridRowId, VariableId>>,
    ) {
        let source = author.zip(self.geometry).filter(|(author, geometry)| {
            let context = author.context.graph_context();
            context == Some(geometry.context)
                && author.availability.reason(context, NODE_CREATE).is_none()
        });
        if self.bound == source.map(|(_, geometry)| geometry) {
            return;
        }
        self.retire(ui, grid);
        if let Some((author, geometry)) = source {
            install_handler(
                ui,
                grid,
                Some(Box::new(VariableRowDrag {
                    context: author.context,
                    geometry,
                    definition: author.definition.clone(),
                    rows: visible.clone(),
                    drops: self.drops.clone(),
                })),
            );
            self.bound = Some(geometry);
        }
    }
}

fn install_handler(
    ui: &mut DeclarativeUi,
    grid: WidgetId,
    handler: Option<Box<dyn TreeGridRowDragHandler>>,
) {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(grid, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<TreeGrid>()
                .expect("member grid")
                .set_row_drag_handler(handler);
        });
}

struct VariableRowDrag {
    context: DeclarationContext,
    geometry: CanvasGeometry,
    definition: Arc<BlueprintDefinition>,
    rows: Rc<BTreeMap<TreeGridRowId, VariableId>>,
    drops: Rc<RefCell<Vec<BlueprintVariableDrop>>>,
}

impl VariableRowDrag {
    fn member(&self, row: TreeGridRowId) -> Option<&VariableDeclaration> {
        let id = self.rows.get(&row)?;
        self.definition
            .variables
            .iter()
            .find(|member| member.id == *id)
    }
}

impl TreeGridRowDragHandler for VariableRowDrag {
    fn drag_label(&self, row: TreeGridRowId) -> Option<&str> {
        Some(&self.member(row)?.name)
    }

    fn drop_row(&mut self, row: TreeGridRowId, point: Vec2, modifiers: UiModifiers) {
        if self.geometry.screen_to_document(point).is_none() {
            return;
        }
        let Some(member) = self.member(row) else {
            return;
        };
        let mode = match (modifiers.control || modifiers.command, modifiers.alt) {
            (true, false) => BlueprintVariableDropMode::Get,
            (false, true) => BlueprintVariableDropMode::Set,
            _ => BlueprintVariableDropMode::Choose,
        };
        self.drops.borrow_mut().push(BlueprintVariableDrop {
            context: self.geometry.context,
            geometry: self.geometry,
            variable: variable_ref(self.context, member.id),
            label: member.name.clone(),
            point,
            mode,
        });
    }
}
