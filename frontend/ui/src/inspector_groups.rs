//! Stable mount points for the UI editor's Inspector sections.
use editor_ui_shared::TemplateInstance;
use eui::{BuildOutput, DeclarativeError, UiScene, WidgetId};
use eui_components::inspector::InspectorPanel;

use super::{Key, is_coordinate, templates};

const CONTAINERS: [&str; 8] = [
    "ui-inspector-basic-rows",
    "ui-inspector-slot-rows",
    "ui-inspector-padding-rows",
    "ui-inspector-margin-summary",
    "ui-inspector-attribute-rows",
    "ui-inspector-event-rows",
    "ui-inspector-coordinate-rows",
    "ui-inspector-render-rows",
];

fn group(field: &str) -> usize {
    match field {
        "slot.item.margin" => 3,
        crate::inspector_schema::RENDER_SURFACE_FIELD => 7,
        _ if is_coordinate(field) => 6,
        _ if field.starts_with("behavior.event:") => 5,
        _ if field.starts_with("attribute.") => 4,
        _ if field.starts_with("slot.item.margin.") => 2,
        _ if field.starts_with("slot.") || field.starts_with("anchor.") => 1,
        _ => 0,
    }
}

pub(super) struct InspectorRowGroups {
    panels: [InspectorPanel<Key, TemplateInstance>; CONTAINERS.len()],
}

impl InspectorRowGroups {
    pub fn new(
        id: impl Fn(&str) -> Result<WidgetId, DeclarativeError>,
    ) -> Result<Self, DeclarativeError> {
        Ok(Self {
            panels: CONTAINERS
                .map(|name| id(name).map(InspectorPanel::new))
                .into_iter()
                .collect::<Result<Vec<_>, _>>()?
                .try_into()
                .ok()
                .expect("one panel per declared mount point"),
        })
    }

    pub fn row(&mut self, key: &Key) -> Option<&mut TemplateInstance> {
        self.panels[group(&key.field)].row(key)
    }

    pub fn owner_for_widget(&self, id: WidgetId) -> Option<&Key> {
        self.panels
            .iter()
            .find_map(|panel| panel.owner_for_widget(id))
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.panels
            .iter_mut()
            .flat_map(InspectorPanel::rows_mut)
            .map(TemplateInstance::output_mut)
            .collect()
    }

    pub fn reconcile(
        &mut self,
        scene: &mut UiScene,
        desired: &[Key],
        theme: &eui::Theme,
    ) -> Result<usize, DeclarativeError> {
        let mut groups: [Vec<Key>; CONTAINERS.len()] = Default::default();
        for key in desired {
            groups[group(&key.field)].push(key.clone());
        }
        let mut layouts = 0;
        for (panel, keys) in self.panels.iter_mut().zip(groups) {
            layouts +=
                usize::from(panel.reconcile(scene, &keys, |key| templates::build(key, theme))?);
        }
        Ok(layouts)
    }
}
