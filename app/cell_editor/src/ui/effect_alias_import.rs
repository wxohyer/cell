//! Explicit resource binding for raw Effect descriptors imported through the unified chooser.
use super::*;
use crate::resource_package_picker::ImportTarget;
use cell_3d::asset::{AssetData, AssetDocument};
use cell_3d::effects::{EffectResourceSource, ResourceKind};
use cell_project::{ImportAssetIdentity, ImportAssetTarget, ProjectImportFile};
use eui::{Button, Label, Modal, Select, SelectOption, UiAction};
use std::collections::BTreeMap;

pub(super) struct EffectAliasImport {
    target: ImportTarget,
    file: ProjectImportFile,
    requirements: Vec<(String, db::AssetKind)>,
    options: Vec<(db::AssetKind, db::AssetId, String)>,
    aliases: BTreeMap<String, ImportAssetTarget>,
}

fn alias_requirements(bytes: &[u8]) -> Result<Vec<(String, db::AssetKind)>, String> {
    let document = AssetDocument::decode(bytes).map_err(|error| error.to_string())?;
    let AssetData::Effect(effect) = document.data else {
        return Err("文件不是特效描述".into());
    };
    let mut requirements = BTreeMap::new();
    for resource in effect.resources {
        let EffectResourceSource::Alias { alias } = resource.source else {
            continue;
        };
        let kind = match resource.kind {
            ResourceKind::Texture => db::AssetKind::Texture,
            ResourceKind::Model => db::AssetKind::Model,
        };
        if let Some(previous) = requirements.insert(alias.clone(), kind.clone())
            && previous != kind
        {
            return Err(format!("特效别名 {alias} 同时用于纹理和模型，无法绑定"));
        }
    }
    Ok(requirements.into_iter().collect())
}

impl EffectAliasImport {
    fn current_options(&self) -> impl Iterator<Item = &(db::AssetKind, db::AssetId, String)> {
        let required = &self.requirements[self.aliases.len()].1;
        self.options
            .iter()
            .filter(move |(kind, _, _)| kind == required)
    }

    fn choose(&mut self, index: usize) -> bool {
        let Some((_, asset, _)) = self.current_options().nth(index) else {
            return false;
        };
        let identity = ImportAssetIdentity {
            asset: *asset,
            revision: None,
        };
        let alias = self.requirements[self.aliases.len()].0.clone();
        self.aliases
            .insert(alias, ImportAssetTarget::Existing(identity));
        true
    }
}

impl CellEditor {
    pub(super) fn begin_effect_alias_import(
        &mut self,
        target: ImportTarget,
        file: ProjectImportFile,
    ) -> ProjectControllerOutcome {
        let requirements = match alias_requirements(&file.bytes) {
            Ok(requirements) => requirements,
            Err(error) => return crate::scene_ui::warning(error),
        };
        if requirements.is_empty() {
            return self.project_controller.import_effect_descriptor(
                target.project,
                target.destination,
                file.name,
                file.bytes,
                BTreeMap::new(),
            );
        }
        let kinds = requirements
            .iter()
            .map(|(_, kind)| kind.clone())
            .collect::<Vec<_>>();
        let options = match self.project_controller.effect_alias_options(
            target.project,
            target.revision,
            &kinds,
        ) {
            Ok(options) => options,
            Err(error) => return crate::scene_ui::warning(error),
        };
        if let Some((alias, kind)) = requirements
            .iter()
            .find(|(_, required)| !options.iter().any(|(kind, _, _)| kind == required))
        {
            return crate::scene_ui::warning(format!(
                "别名 {alias} 没有可绑定的{}。{}，或使用含依赖的 .cellpack。",
                kind_label(kind),
                if *kind == db::AssetKind::Texture {
                    "请先导入含贴图的 GLB（普通图片不是特效纹理）"
                } else {
                    "请先导入模型"
                },
            ));
        }
        self.effect_alias_import = Some(EffectAliasImport {
            target,
            file,
            requirements,
            options,
            aliases: BTreeMap::new(),
        });
        self.sync_effect_alias_import();
        crate::scene_ui::status("请为特效别名选择项目资源")
    }

    fn sync_effect_alias_import(&mut self) {
        let scene = self.declarative.runtime_mut().scene_mut();
        if let Some(state) = &self.effect_alias_import {
            let step = state.aliases.len();
            let (alias, kind) = &state.requirements[step];
            let text = format!(
                "{}/{} · {}：{}",
                step + 1,
                state.requirements.len(),
                kind_label(kind),
                alias,
            );
            scene.with_widget_mut(self.ids.effect_alias_label, |w| {
                w.as_any_mut()
                    .downcast_mut::<Label>()
                    .expect("alias label")
                    .set_text(text);
            });
            let items = state
                .current_options()
                .map(|(_, id, path)| SelectOption::new(id.to_string(), path.clone()))
                .collect();
            scene.with_widget_mut(self.ids.effect_alias_choice, |w| {
                let select = w
                    .as_any_mut()
                    .downcast_mut::<Select>()
                    .expect("alias choice");
                select.set_option_items(items);
                select.set_selected(None);
            });
            scene.with_widget_mut(self.ids.effect_alias_next, |w| {
                let button = w.as_any_mut().downcast_mut::<Button>().expect("alias next");
                button.set_enabled(false);
                button.set_label(if step + 1 == state.requirements.len() {
                    "导入特效"
                } else {
                    "下一项"
                });
            });
        }
        scene.with_widget_mut(self.ids.effect_alias_modal, |w| {
            w.as_any_mut()
                .downcast_mut::<Modal>()
                .expect("alias modal")
                .set_visible(self.effect_alias_import.is_some());
        });
    }

    pub(super) fn handle_effect_alias_import_action(&mut self, action: &UiAction) -> bool {
        let Some(state) = &self.effect_alias_import else {
            return false;
        };
        if (action.source == self.ids.effect_alias_cancel && action.kind == UiActionKind::Activated)
            || (action.source == self.ids.effect_alias_modal
                && action.kind == UiActionKind::Dismissed)
        {
            self.effect_alias_import = None;
            self.sync_effect_alias_import();
            let outcome = crate::scene_ui::status("已取消导入特效");
            self.apply_project_outcome(outcome);
            return true;
        }
        let selected = || {
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.ids.effect_alias_choice, |w| {
                    w.as_any()
                        .downcast_ref::<Select>()
                        .expect("alias choice")
                        .selected()
                })
                .flatten()
        };
        if action.source == self.ids.effect_alias_choice
            && action.kind == UiActionKind::SelectionChanged
        {
            let enabled = selected().is_some();
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.effect_alias_next,
                |w| {
                    w.as_any_mut()
                        .downcast_mut::<Button>()
                        .expect("alias next")
                        .set_enabled(enabled);
                },
            );
            return true;
        }
        if action.source != self.ids.effect_alias_next || action.kind != UiActionKind::Activated {
            return false;
        }
        let Some(index) = selected() else {
            return true;
        };
        let origin = if self.project_switch_pending()
            || state.target.generation != self.project_controller.application_session_generation()
        {
            Err("项目会话已切换，未导入此前选择的特效".into())
        } else {
            self.project_controller
                .validate_effect_alias_origin(state.target.project, state.target.revision)
        };
        if let Err(error) = origin {
            self.effect_alias_import = None;
            self.sync_effect_alias_import();
            self.apply_project_outcome(crate::scene_ui::warning(error));
            return true;
        }
        let state = self.effect_alias_import.as_mut().expect("alias state");
        if !state.choose(index) {
            return true;
        }
        if state.aliases.len() == state.requirements.len() {
            let state = self
                .effect_alias_import
                .take()
                .expect("completed alias state");
            self.sync_effect_alias_import();
            let outcome = self.project_controller.import_effect_descriptor_at(
                state.target.project,
                state.target.destination,
                state.file.name,
                state.file.bytes,
                state.aliases,
                Some(state.target.revision),
            );
            self.apply_project_outcome(outcome);
        } else {
            self.sync_effect_alias_import();
        }
        true
    }
}

fn kind_label(kind: &db::AssetKind) -> &'static str {
    if *kind == db::AssetKind::Texture {
        "纹理"
    } else {
        "模型"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    const ENGINE: &str = include_str!("../../../../three_d/src/effects/fixtures/engine.fx");

    #[test]
    fn raw_effect_aliases_are_explicit_and_sorted() {
        let aliases = alias_requirements(ENGINE.as_bytes()).unwrap();
        assert_eq!(
            aliases,
            ["fx.flow", "fx.smoke", "fx.spark"]
                .map(|name| (name.to_owned(), db::AssetKind::Texture)),
        );
        let shared = ENGINE.replace("fx.flow", "fx.smoke");
        assert_eq!(alias_requirements(shared.as_bytes()).unwrap().len(), 2);
        assert!(alias_requirements(b"invalid json").is_err());
    }

    #[test]
    fn chooser_starts_unbound_and_only_accepts_requested_kind() {
        let mut ids = SequenceIdGenerator::new(53);
        let project = ids.generate();
        let model = ids.generate();
        let texture = ids.generate();
        let mut state = EffectAliasImport {
            target: ImportTarget {
                project,
                destination: cell_project::ProjectEntryRef::Project { id: project },
                generation: 0,
                revision: cell_project::ProjectRevision::new(0),
                document_limits: false,
            },
            file: ProjectImportFile {
                name: "test.fx".into(),
                bytes: vec![],
            },
            requirements: vec![
                ("texture".into(), db::AssetKind::Texture),
                ("model".into(), db::AssetKind::Model),
            ],
            options: vec![
                (db::AssetKind::Model, model, "model.glb".into()),
                (db::AssetKind::Texture, texture, "texture.png".into()),
            ],
            aliases: BTreeMap::new(),
        };
        assert!(state.aliases.is_empty());
        assert!(!state.choose(1));
        assert!(state.choose(0));
        assert_eq!(
            state.aliases["texture"],
            ImportAssetTarget::Existing(ImportAssetIdentity {
                asset: texture,
                revision: None
            },)
        );
        assert!(state.choose(0));
        assert_eq!(
            state.aliases["model"],
            ImportAssetTarget::Existing(ImportAssetIdentity {
                asset: model,
                revision: None
            },)
        );
    }
}
