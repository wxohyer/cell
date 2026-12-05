//! 火焰属性页的对象投影和临时预览编辑。

use super::{emitter_page::EmitterPage, force_page::ForcePage, simulation_pages::SimulationPages};
use crate::collider_page::ColliderPage;
use cell_fire_lab::FireLab;
use eui::{Label, Switch, UiAction, UiScene, WidgetId};
use eui_winit::EuiApplication;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selection {
    Simulation,
    Emitters,
    Emitter,
    Forces,
    Wind,
    Collider,
}

impl Selection {
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "simulation" => Self::Simulation,
            "emitters" => Self::Emitters,
            "emitter" => Self::Emitter,
            "forces" => Self::Forces,
            "wind" => Self::Wind,
            _ => return None,
        })
    }
}

pub(crate) struct FireInspector {
    pub(crate) title: WidgetId,
    force_title: WidgetId,
    pub(crate) collider: ColliderPage,
    force_target: WidgetId,
    pub(crate) pages: SimulationPages,
    pub(crate) force: ForcePage,
    pub(crate) emitter: EmitterPage,
}

impl FireInspector {
    pub(crate) fn new(id: impl Fn(&str) -> WidgetId) -> Self {
        Self {
            title: id("emitter-title"),
            force_title: id("force-title"),
            collider: ColliderPage::new(&id),
            force_target: id("force-target-title"),
            pages: SimulationPages::new(&id),
            force: ForcePage::new(&id),
            emitter: EmitterPage::new(&id),
        }
    }

    pub(crate) fn set_object_names(&self, lab: &mut FireLab, emitter: &str, force: &str) {
        let scene = lab.runtime_mut().scene_mut();
        label(scene, self.title, emitter.to_owned());
        label(scene, self.force_title, force.to_owned());
        label(scene, self.force_target, emitter.to_owned());
    }

    pub(crate) fn reset(&self, lab: &mut FireLab) {
        self.pages.reset(lab);
        self.force.project(lab);
        self.emitter.project(lab);
    }

    pub(crate) fn apply_preview_edit(&mut self, lab: &mut FireLab, action: &UiAction) -> bool {
        if self.force.route(lab, action) {
            self.emitter.project_force(lab);
            return true;
        }
        if self.emitter.route(lab, action) {
            self.force.project(lab);
            return true;
        }
        self.pages.route(lab, action)
    }

    pub(crate) fn project(&mut self, lab: &mut FireLab, selection: Selection) -> bool {
        let changed = self.pages.select(lab.runtime_mut().scene_mut(), selection);
        changed | (selection == Selection::Emitter && self.emitter.project_active(lab))
    }
}

pub(crate) fn set_switch(scene: &mut UiScene, id: WidgetId, value: bool) {
    scene.with_widget_mut_preserving_structure(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Switch>()
            .expect("属性开关")
            .set_checked(value);
    });
}

pub(crate) fn label(scene: &mut UiScene, id: WidgetId, text: String) -> bool {
    if scene.with_widget(id, |widget| {
        widget
            .as_any()
            .downcast_ref::<Label>()
            .expect("属性标签")
            .text()
            == text
    }) == Some(true)
    {
        return false;
    }
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Label>()
                .expect("属性标签")
                .set_text(text);
        })
        .is_some()
}
