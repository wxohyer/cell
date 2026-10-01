//! Presentation-only grouping; folding retains the field widgets and their IDs.
use editor_ui_shared::{
    TemplateInstance,
    field_rows::{FieldRowKey, KeyedFieldRows},
};
use eui::{BuildOutput, DeclarativeError, UiScene, WidgetId};

use super::Target;

pub(super) struct InspectorRowGroups {
    basic: KeyedFieldRows<Target>,
    attributes: KeyedFieldRows<Target>,
    events: KeyedFieldRows<Target>,
    slot: KeyedFieldRows<Target>,
    padding: KeyedFieldRows<Target>,
    summary: KeyedFieldRows<Target>,
}

impl InspectorRowGroups {
    pub fn new(
        basic: WidgetId,
        slot: WidgetId,
        padding: WidgetId,
        summary: WidgetId,
        attributes: WidgetId,
        events: WidgetId,
    ) -> Self {
        Self {
            basic: KeyedFieldRows::new_stretched(basic),
            attributes: KeyedFieldRows::new_stretched(attributes),
            events: KeyedFieldRows::new_stretched(events),
            slot: KeyedFieldRows::new_stretched(slot),
            padding: KeyedFieldRows::new_stretched(padding),
            summary: KeyedFieldRows::new_stretched(summary),
        }
    }

    pub fn row(&mut self, key: &FieldRowKey<Target>) -> Option<&mut TemplateInstance> {
        if key.field.starts_with("behavior.event:") {
            self.events.row(key)
        } else if key.field.starts_with("attribute.") {
            self.attributes.row(key)
        } else if key.field == "slot.item.margin" {
            self.summary.row(key)
        } else if key.field.starts_with("slot.item.margin.") {
            self.padding.row(key)
        } else if key.field.starts_with("slot.") || key.field.starts_with("anchor.") {
            self.slot.row(key)
        } else {
            self.basic.row(key)
        }
    }

    pub fn owner_for_widget(&self, id: WidgetId) -> Option<&FieldRowKey<Target>> {
        self.basic
            .owner_for_widget(id)
            .or_else(|| self.attributes.owner_for_widget(id))
            .or_else(|| self.events.owner_for_widget(id))
            .or_else(|| self.slot.owner_for_widget(id))
            .or_else(|| self.padding.owner_for_widget(id))
            .or_else(|| self.summary.owner_for_widget(id))
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        let mut outputs = self.basic.outputs_mut();
        outputs.extend(self.attributes.outputs_mut());
        outputs.extend(self.events.outputs_mut());
        outputs.extend(self.slot.outputs_mut());
        outputs.extend(self.padding.outputs_mut());
        outputs.extend(self.summary.outputs_mut());
        outputs
    }

    pub fn reconcile(
        &mut self,
        scene: &mut UiScene,
        desired: &[FieldRowKey<Target>],
        mut build: impl FnMut(&FieldRowKey<Target>) -> Result<TemplateInstance, DeclarativeError>,
    ) -> Result<(), DeclarativeError> {
        let mut basic = Vec::new();
        let mut attributes = Vec::new();
        let mut events = Vec::new();
        let mut slot = Vec::new();
        let mut padding = Vec::new();
        let mut summary = Vec::new();
        for key in desired {
            if key.field.starts_with("behavior.event:") {
                events.push(key.clone());
            } else if key.field.starts_with("attribute.") {
                attributes.push(key.clone());
            } else if key.field == "slot.item.margin" {
                summary.push(key.clone());
            } else if key.field.starts_with("slot.item.margin.") {
                padding.push(key.clone());
            } else if key.field.starts_with("slot.") || key.field.starts_with("anchor.") {
                slot.push(key.clone());
            } else {
                basic.push(key.clone());
            }
        }
        self.basic.reconcile(scene, &basic, &mut build)?;
        self.attributes.reconcile(scene, &attributes, &mut build)?;
        self.events.reconcile(scene, &events, &mut build)?;
        self.slot.reconcile(scene, &slot, &mut build)?;
        self.padding.reconcile(scene, &padding, &mut build)?;
        self.summary.reconcile(scene, &summary, &mut build)?;
        Ok(())
    }
}
