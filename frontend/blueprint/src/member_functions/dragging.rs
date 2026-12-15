//! Only declaration rows can create a call. Parameters and their groups stay selectable.
use super::*;
use crate::{blueprint_availability::NODE_CREATE, blueprint_surface::CanvasGeometry};
use blueprint_editor::NodeTemplate;
use eui::{TreeGridRowDragHandler, UiModifiers};
use math::{Rect, Vec2};
use std::{cell::RefCell, mem, rc::Rc};

#[derive(Debug, PartialEq)]
pub struct FunctionDrop {
    pub geometry: CanvasGeometry,
    pub point: Vec2,
    pub(crate) template: NodeTemplate,
    pub(crate) interface: cell_semantics::SemanticRef,
}

#[derive(Default)]
pub(super) struct DragSource {
    geometry: Option<CanvasGeometry>,
    bound: Option<CanvasGeometry>,
    visible: Rc<BTreeMap<TreeGridRowId, usize>>,
    drops: Rc<RefCell<Vec<FunctionDrop>>>,
}

impl MemberFunctionsPanel {
    pub fn set_drop_geometry(&mut self, ui: &mut DeclarativeUi, geometry: Option<CanvasGeometry>) {
        if self.drag.geometry != geometry {
            self.drag.geometry = geometry;
            self.sync_drag_source(ui);
        }
    }

    pub fn take_drops(&mut self) -> Vec<FunctionDrop> {
        mem::take(&mut *self.drag.drops.borrow_mut())
    }

    pub(super) fn reset_drag_rows(
        &mut self,
        ui: &mut DeclarativeUi,
        visible: BTreeMap<TreeGridRowId, usize>,
    ) {
        self.drag.visible = Rc::new(visible);
        if self.drag.bound.take().is_some() {
            self.drag.drops.borrow_mut().clear();
            self.install_drag_handler(ui, None);
        }
    }

    pub(super) fn sync_drag_source(&mut self, ui: &mut DeclarativeUi) {
        let source = self
            .author
            .as_ref()
            .zip(self.drag.geometry)
            .filter(|(author, geometry)| {
                let context = author.context.graph_context();
                self.dialog.is_none()
                    && self.pending.is_none()
                    && context == Some(geometry.context)
                    && author.availability.reason(context, NODE_CREATE).is_none()
            });
        let bound = source.map(|(_, geometry)| geometry);
        if self.drag.bound == bound {
            return;
        }
        self.drag.bound = bound;
        self.drag.drops.borrow_mut().clear();
        self.install_drag_handler(
            ui,
            source.map(|(author, geometry)| {
                Box::new(FunctionRowDrag {
                    geometry,
                    definition: author.definition.clone(),
                    rows: self.drag.visible.clone(),
                    drops: self.drag.drops.clone(),
                }) as Box<dyn TreeGridRowDragHandler>
            }),
        );
    }

    fn install_drag_handler(
        &self,
        ui: &mut DeclarativeUi,
        handler: Option<Box<dyn TreeGridRowDragHandler>>,
    ) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.id("function-grid"), |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TreeGrid>()
                    .unwrap()
                    .set_row_drag_handler(handler);
            });
    }
}

struct FunctionRowDrag {
    geometry: CanvasGeometry,
    definition: Arc<BlueprintDefinition>,
    rows: Rc<BTreeMap<TreeGridRowId, usize>>,
    drops: Rc<RefCell<Vec<FunctionDrop>>>,
}

impl TreeGridRowDragHandler for FunctionRowDrag {
    fn drag_label(&self, row: TreeGridRowId) -> Option<&str> {
        Some(&self.definition.interfaces.get(*self.rows.get(&row)?)?.name)
    }

    fn drag_preview_rect(&self, label: &str, font_size: f32) -> Rect {
        let text = eui::widgets::widget::estimate_text_size(label, font_size);
        let width = (text.x.ceil() + 22.).clamp(48., 192.);
        Rect::from_min_max(Vec2::new(-width, 0.), Vec2::new(0., 30.))
    }

    fn drop_row(&mut self, row: TreeGridRowId, point: Vec2, _: UiModifiers) {
        let Some(item) = self
            .rows
            .get(&row)
            .and_then(|&index| self.definition.interfaces.get(index))
        else {
            return;
        };
        let template = match item.kind {
            InterfaceKind::Function => NodeTemplate::CallFunction,
            InterfaceKind::Task => NodeTemplate::CallTask,
            _ => return,
        };
        if self.geometry.screen_to_document(point).is_some() {
            self.drops.borrow_mut().push(FunctionDrop {
                geometry: self.geometry,
                point,
                template,
                interface: member_ref(
                    self.geometry.context.asset.into_raw(),
                    self.definition.id,
                    "interfaces",
                    item.id,
                ),
            });
        }
    }
}
