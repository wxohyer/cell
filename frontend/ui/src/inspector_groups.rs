//! 将属性行挂载到 UI 编辑器声明的各个分组。
use editor_ui_shared::TemplateInstance;
use eui::{BuildOutput, DeclarativeError, UiScene, WidgetId};
use eui_components::inspector::InspectorPanel;

use std::collections::BTreeSet;

use super::{Key, is_coordinate, templates};

const CONTAINERS: [&str; 9] = [
    "ui-inspector-basic-rows",
    "ui-inspector-slot-rows",
    "ui-inspector-padding-rows",
    "ui-inspector-margin-summary",
    "ui-inspector-attribute-rows",
    "ui-inspector-event-rows",
    "ui-inspector-coordinate-rows",
    "ui-inspector-render-rows",
    "ui-inspector-typography-rows",
];

pub(super) fn is_core_typography_attribute(field: &str) -> bool {
    matches!(
        field,
        "attribute.font-family"
            | "attribute.font-size"
            | "attribute.font-weight"
            | "attribute.text-align"
    )
}

pub(super) fn is_typography_attribute(field: &str, has_core_typography: bool) -> bool {
    is_core_typography_attribute(field) || (has_core_typography && field == "attribute.color")
}

fn group(field: &str, has_core_typography: bool) -> usize {
    match field {
        "slot.item.margin" => 3,
        crate::inspector_schema::RENDER_SURFACE_FIELD => 7,
        _ if is_coordinate(field) => 6,
        _ if field.starts_with("behavior.event:") => 5,
        _ if is_typography_attribute(field, has_core_typography) => 8,
        _ if field.starts_with("attribute.") => 4,
        _ if field.starts_with("slot.item.margin.") => 2,
        _ if field.starts_with("slot.") || field.starts_with("anchor.") => 1,
        _ => 0,
    }
}

pub(super) struct InspectorRowGroups {
    panels: [InspectorPanel<Key, TemplateInstance>; CONTAINERS.len()],
    has_core_typography: bool,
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
            has_core_typography: false,
        })
    }

    pub fn row(&mut self, key: &Key) -> Option<&mut TemplateInstance> {
        self.panels[group(&key.field, self.has_core_typography)].row(key)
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

    /// 属性组窗口化挂载：`attribute` 为 Some 时属性组只挂载窗口内（及
    /// 钉住）的行，上下占位撑起滚动尺寸；其余分组全量挂载。
    pub fn reconcile_windowed(
        &mut self,
        scene: &mut UiScene,
        desired: &[Key],
        has_core_typography: bool,
        theme: &eui::Theme,
        attribute: Option<&AttributeWindow>,
    ) -> Result<usize, DeclarativeError> {
        self.has_core_typography = has_core_typography;
        let mut groups: [Vec<Key>; CONTAINERS.len()] = Default::default();
        for key in desired {
            groups[group(&key.field, has_core_typography)].push(key.clone());
        }
        let mut layouts = 0;
        for (index, (panel, keys)) in self.panels.iter_mut().zip(groups).enumerate() {
            if index == 4
                && let Some(window) = attribute
            {
                let mounted: Vec<Key> = keys
                    .into_iter()
                    .filter(|key| window.mounted.contains(key))
                    .collect();
                layouts += usize::from(panel.reconcile_windowed(
                    scene,
                    &mounted,
                    window.top_spacer,
                    window.bottom_spacer,
                    |key| templates::build(key, theme),
                )?);
            } else {
                layouts += usize::from(
                    panel.reconcile(scene, &keys, |key| templates::build(key, theme))?,
                );
            }
        }
        Ok(layouts)
    }

    /// 某行当前是否真正挂载（虚拟化窗口外为 false）。
    pub fn is_mounted(&self, key: &Key) -> bool {
        self.panels[group(&key.field, self.has_core_typography)]
            .order()
            .contains(key)
    }
}


/// 属性组虚拟化窗口：挂载集合（含钉住行）与上下占位高度。
pub(super) struct AttributeWindow {
    pub mounted: BTreeSet<Key>,
    pub top_spacer: f32,
    pub bottom_spacer: f32,
}
