//! 参考模型的预览动画来自视口当前获授权的快照。选项序号仅在该快照和当前选择内有效。
use super::*;
use cell_3d::{
    animation::AnimationAsset,
    asset::AssetRef,
    effects::{EffectResource, EffectResourceSource},
    projection::ResourceVersion,
};
use scene_editor::AssetResourceSnapshot;
use std::sync::{Arc, Weak};

pub(super) struct ModelAnimationPanel {
    section: WidgetId,
    pub(super) select: WidgetId,
    details: WidgetId,
    pub(super) source: Weak<AssetResourceSnapshot>,
}

impl ModelAnimationPanel {
    pub(super) fn new(root: &mut eui::VBox) -> Self {
        let mut body = inspector_vbox();
        let select = add_select_row(&mut body, "预览片段");
        let label = inspector_row_label("");
        let details = label.id();
        push_inspector_row(&mut body, "片段信息", Box::new(label));
        let mut panel = inspector_collapse();
        system_panel::section(&mut panel, "model_animation", "动画", body, true);
        Self {
            section: push_vis(root, Box::new(panel), false),
            select,
            details,
            source: Weak::new(),
        }
    }
}

fn pin(version: ResourceVersion) -> AssetRef {
    AssetRef {
        asset: version.asset,
        revision: Some(version.revision),
    }
}

fn clips<'a>(
    snapshot: &'a AssetResourceSnapshot,
    slot: &EffectResource,
) -> Option<&'a [(ResourceVersion, Arc<AnimationAsset>)]> {
    let EffectResourceSource::Asset(reference) = slot.source else {
        return None;
    };
    let version = snapshot.resolve_version(reference)?;
    snapshot.models.get(&version)?;
    snapshot.model_animations.get(&version).map(Vec::as_slice)
}

impl ParticleInspector {
    /// 仅供工作台将语义选择动作路由到当前面板。
    pub fn model_animation_select(&self) -> WidgetId {
        self.model_animation.select
    }

    pub(crate) fn sync_model_animations(
        &mut self,
        ui: &mut DeclarativeUi,
        source: Option<&Arc<AssetResourceSnapshot>>,
    ) {
        let source = source
            .filter(|snapshot| {
                self.preview_authorized
                    && self.baseline.as_ref().is_some_and(|base| {
                        snapshot.project == base.version.project
                            && snapshot.project_revision == base.version.project_revision
                            && snapshot.root.asset == base.version.asset
                    })
            })
            .map(Arc::downgrade)
            .unwrap_or_default();
        if self.model_animation.source.ptr_eq(&source) {
            return;
        }
        self.model_animation.source = source;
        if matches!(self.selected, ParticleSelection::Resource(_)) {
            self.option_generation = self.option_generation.wrapping_add(1);
            self.refresh(ui);
        }
    }

    fn selected_model_slot(&self) -> Option<usize> {
        let ParticleSelection::Resource(index) = self.selected else {
            return None;
        };
        matches!(
            self.object_transform(),
            Some(ParticleTransformTarget::ModelReference(_))
        )
        .then_some(index)
    }

    pub(super) fn refresh_model_animation(&self, scene: &mut eui::UiScene) {
        let panel = &self.model_animation;
        let slot = self
            .selected_model_slot()
            .and_then(|index| self.draft.as_ref()?.resources.get(index));
        set_vis(scene, panel.section, slot.is_some());
        let Some(slot) = slot else {
            return;
        };
        let source = panel.source.upgrade();
        let available = source
            .as_deref()
            .filter(|_| self.preview_authorized)
            .and_then(|s| clips(s, slot));
        let items = available.unwrap_or_default();
        let key = |index: usize| format!("{}:{index}", self.option_generation);
        let mut options = vec![eui::SelectOption::new(key(0), "无动画")];
        options.extend(
            items.iter().enumerate().map(|(i, (_, animation))| {
                eui::SelectOption::new(key(i + 1), &animation.clip.name)
            }),
        );
        let selected = match slot.preview_animation {
            None => Some(0),
            Some(reference) => items
                .iter()
                .position(|(version, _)| pin(*version) == reference)
                .map(|i| i + 1),
        };
        let details = match selected {
            _ if available.is_none() => "动画信息暂不可用".into(),
            None => "所选片段不可用".into(),
            Some(0) if items.is_empty() => "模型不含动画".into(),
            Some(0) => format!("可选 {} 个片段", items.len()),
            Some(index) => {
                let clip = &items[index - 1].1.clip;
                format!("{:.2} 秒 · {} 条轨道", clip.duration, clip.tracks.len())
            }
        };
        set_select(
            scene,
            panel.select,
            options,
            selected.map(key).as_deref(),
            self.is_writable()
                && available.is_some()
                && (!items.is_empty() || slot.preview_animation.is_some()),
        );
        set_label(scene, panel.details, &details);
    }

    pub(super) fn select_model_animation(&mut self, value: &str) {
        if !self.preview_authorized || self.editing.is_some() || self.pre_edit_draft.is_some() {
            return;
        }
        let (Some(index), Some(source), Ok(choice)) = (
            self.selected_model_slot(),
            self.model_animation.source.upgrade(),
            value.parse::<usize>(),
        ) else {
            return;
        };
        let Some(slot) = self
            .draft
            .as_mut()
            .and_then(|draft| draft.resources.get_mut(index))
        else {
            return;
        };
        let Some(items) = clips(&source, slot) else {
            return;
        };
        let animation = if choice == 0 {
            None
        } else if let Some((version, _)) = items.get(choice - 1) {
            Some(pin(*version))
        } else {
            return;
        };
        if slot.preview_animation != animation {
            slot.preview_animation = animation;
            self.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particle_editor::tests::inspector_fixture;
    use cell_3d::animation::AnimationClip;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn model_animation_requires_current_snapshot_and_stages_an_exact_pin() {
        let (mut ui, mut panel, mut author, lease) = inspector_fixture();
        let mut source = crate::effect_preview::tests::reference_fixture();
        let model = *source.models.keys().next().unwrap();
        let version = ResourceVersion {
            asset: SystemIdGenerator.generate(),
            revision: SystemIdGenerator.generate(),
        };
        let animation = Arc::new(AnimationAsset {
            clip: AnimationClip {
                name: "Walk".into(),
                duration: 1.25,
                tracks: vec![],
            },
        });
        Arc::make_mut(&mut source)
            .model_animations
            .insert(model, vec![(version, animation)]);
        let original = source.effects[&source.root].as_ref().clone();
        author.project = source.project;
        author.asset = source.root.asset;
        author.project_revision = source.project_revision;
        author.saved_revision = Some(source.root.revision);
        author.document.bytes = Arc::new(
            AssetDocument::new(AssetData::Effect(original.clone()))
                .encode()
                .unwrap(),
        )
        .into();
        panel.sync(
            &mut ui,
            Some(EffectAuthorFrame {
                project: author.project,
                asset: author.asset,
                project_revision: author.project_revision,
                lease,
                author: Some(&author),
                writable: true,
                pending: false,
                unknown: false,
                error: None,
            }),
        );
        panel.set_selected(&mut ui, ParticleSelection::Resource(1));
        let widget = panel.model_animation_select();
        let choice = |ui: &DeclarativeUi, index: usize| {
            ui.runtime()
                .scene()
                .with_widget(widget, |widget| {
                    let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
                    assert!(select.is_enabled());
                    assert_eq!(select.options()[1].label(), "Walk");
                    UiAction::new(select.id(), UiActionKind::SelectionChanged).with_value(
                        UiActionValue::Selection {
                            index,
                            key: Some(UiSelectionKey::Text(select.options()[index].value().into())),
                        },
                    )
                })
                .unwrap()
        };
        panel.sync_model_animations(&mut ui, Some(&source));
        let stale = choice(&ui, 1);
        let mut unrelated = source.as_ref().clone();
        unrelated.project = SystemIdGenerator.generate();
        let unrelated = Arc::new(unrelated);
        panel.sync_model_animations(&mut ui, Some(&unrelated));
        panel.action(&mut ui, &stale);
        assert_eq!(panel.draft(), Some(&original));
        panel.sync_model_animations(&mut ui, Some(&source));
        panel.action(&mut ui, &stale);
        assert!(!panel.can_apply());

        let walk = choice(&ui, 1);
        assert!(matches!(
            panel.action(&mut ui, &walk),
            Some(EffectAuthorDecision::Updated)
        ));
        let mut expected = original.clone();
        expected.resources[1].preview_animation = Some(pin(version));
        assert_eq!(panel.draft(), Some(&expected));
        assert_eq!(panel.baseline.as_ref().unwrap().definition, original);
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(panel.model_animation.details, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Label>()
                        .unwrap()
                        .text()
                        .to_owned()
                })
                .as_deref(),
            Some("1.25 秒 · 0 条轨道")
        );
        let none = choice(&ui, 0);
        panel.action(&mut ui, &none);
        assert_eq!(panel.draft(), Some(&original));
        assert!(!panel.can_apply());
        assert!(panel.undo(&mut ui));
        assert_eq!(panel.draft(), Some(&expected));
        assert!(panel.cancel(&mut ui));
        assert_eq!(panel.draft(), Some(&original));
        let walk = choice(&ui, 1);
        panel.action(&mut ui, &walk);
        let Some(EffectAuthorDecision::Apply(request)) = panel.apply(&mut ui) else {
            panic!("动画修改应由应用按钮统一提交");
        };
        assert_eq!(request.definition, expected);
        assert!(
            request
                .semantic_request(SystemIdGenerator.generate())
                .is_ok()
        );
        assert!(panel.apply(&mut ui).is_none());
    }
}
