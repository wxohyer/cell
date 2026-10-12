//! Retained temporary recipe controls; all changes rebuild a derived preview only.
use super::*;
impl RaytraceApp {
    pub(super) fn number_control(&mut self, name: &str, value: f64, enabled: bool) {
        if let Some(id) = self.ui.output().id(name) {
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(n) = w.as_any_mut().downcast_mut::<eui::InputNumber>() {
                        n.set_value(value);
                        n.set_enabled(enabled);
                    }
                });
        }
    }
    pub(super) fn check_control(&mut self, name: &str, value: bool, enabled: bool) {
        if let Some(id) = self.ui.output().id(name) {
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(n) = w.as_any_mut().downcast_mut::<eui::Checkbox>() {
                        n.set_checked(value);
                        n.set_enabled(enabled);
                    }
                });
        }
    }
    pub(super) fn sync_recipe_controls(&mut self) {
        let stage = self
            .stage
            .stage_recipe
            .clone()
            .or_else(|| match self.stage.stage {
                StageKind::Preset(p) => Some(StageRecipe::from_preset(p)),
                _ => None,
            });
        self.set_text(
            "lab.stage-preset",
            stage
                .as_ref()
                .map(|r| r.preset.map(|p| p.label()).unwrap_or("自定义展示"))
                .unwrap_or("无展示方案"),
        );
        self.check_control(
            "stage-enabled",
            stage.as_ref().is_some_and(|r| r.enabled),
            stage.is_some(),
        );
        self.check_control(
            "stage-fit",
            stage.as_ref().is_none_or(|r| r.fit_model),
            stage.is_some(),
        );
        self.number_control(
            "stage-scale",
            stage.as_ref().map_or(1., |r| r.scale),
            stage.is_some(),
        );
        self.number_control(
            "stage-yaw",
            stage.as_ref().map_or(0., |r| r.rotation_y_degrees),
            stage.is_some(),
        );
        let opts = stage
            .as_ref()
            .map(|r| {
                r.parts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        eui::SelectOption::new(
                            i.to_string(),
                            format!("{} · {}", i + 1, p.kind.label()),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.select("stage-part", Some(opts), &self.selected_part.to_string());
        let part = stage.as_ref().and_then(|r| r.parts.get(self.selected_part));
        self.check_control(
            "part-visible",
            part.is_some_and(|p| p.visible),
            part.is_some(),
        );
        self.check_control(
            "part-locked",
            part.is_some_and(|p| p.locked),
            part.is_some(),
        );
        let enabled = part.is_some_and(|p| !p.locked);
        for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
            self.number_control(
                &format!("part-size-{axis}"),
                part.map_or(1., |p| p.size[i]),
                enabled && part.is_some_and(|p| p.kind.uses_size_axis(i)),
            );
            self.number_control(
                &format!("part-{axis}"),
                part.map_or(0., |p| p.position[i]),
                enabled,
            );
        }
        for (name, value) in [
            ("part-yaw", part.map_or(0., |p| p.rotation_y_degrees)),
            ("part-radius", part.map_or(0.04, |p| p.radius)),
            ("part-roughness", part.map_or(0.65, |p| p.roughness as f64)),
            ("part-metallic", part.map_or(0., |p| p.metallic as f64)),
        ] {
            self.number_control(
                name,
                value,
                enabled && (name != "part-radius" || part.is_some_and(|p| p.kind.uses_radius())),
            );
        }
        for (i, axis) in ["r", "g", "b"].into_iter().enumerate() {
            self.number_control(
                &format!("part-{axis}"),
                part.map_or(0.18, |p| p.color[i] as f64),
                enabled,
            );
        }
        let studio = self
            .stage
            .studio_recipe
            .clone()
            .or_else(|| match self.stage.lighting {
                LightingPreset::Preset(p) => Some(StudioRecipe::from_preset(p)),
                _ => None,
            });
        self.set_text(
            "lab.studio-preset",
            studio
                .as_ref()
                .map(|r| r.preset.map(|p| p.label()).unwrap_or("自定义灯组"))
                .unwrap_or("场景解析灯选择"),
        );
        self.check_control(
            "studio-enabled",
            studio.as_ref().is_some_and(|r| r.enabled),
            studio.is_some(),
        );
        self.check_control(
            "source-lights",
            studio.as_ref().is_none_or(|r| r.include_source_lights),
            studio.is_some(),
        );
        self.number_control(
            "studio-intensity",
            studio.as_ref().map_or(1., |r| r.intensity as f64),
            studio.is_some(),
        );
        let opts = studio
            .as_ref()
            .map(|r| {
                r.lights
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        eui::SelectOption::new(
                            i.to_string(),
                            format!(
                                "灯 {} · {}",
                                i + 1,
                                match p {
                                    StudioLight::Rectangle { .. } => "矩形",
                                    StudioLight::Directional { .. } => "方向",
                                }
                            ),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.select("studio-light", Some(opts), &self.selected_light.to_string());
        let light = studio
            .as_ref()
            .and_then(|r| r.lights.get(self.selected_light));
        let (position, size, radiance, rectangle) = match light {
            Some(StudioLight::Rectangle {
                position,
                size,
                radiance,
                ..
            }) => (*position, *size, *radiance, true),
            Some(StudioLight::Directional {
                direction,
                radiance,
            }) => (*direction, [1.; 2], *radiance, false),
            None => ([0.; 3], [1.; 2], [0.; 3], false),
        };
        for (i, axis) in ["x", "y", "z"].into_iter().enumerate() {
            self.number_control(&format!("light-{axis}"), position[i], light.is_some());
        }
        self.number_control("light-width", size[0], rectangle);
        self.number_control("light-height", size[1], rectangle);
        for (i, axis) in ["r", "g", "b"].into_iter().enumerate() {
            self.number_control(
                &format!("light-{axis}"),
                radiance[i] as f64,
                light.is_some(),
            );
        }
    }
    pub(super) fn change_recipe_number(&mut self, name: &str, v: f64) -> bool {
        if name.starts_with("stage-") || name.starts_with("part-") {
            let Some(mut recipe) =
                self.stage
                    .stage_recipe
                    .clone()
                    .or_else(|| match self.stage.stage {
                        StageKind::Preset(p) => Some(StageRecipe::from_preset(p)),
                        _ => None,
                    })
            else {
                return false;
            };
            match name {
                "stage-scale" => recipe.scale = v,
                "stage-yaw" => recipe.rotation_y_degrees = v,
                _ => {
                    let Some(part) = recipe.parts.get_mut(self.selected_part) else {
                        return false;
                    };
                    if part.locked {
                        return false;
                    }
                    match name {
                        "part-size-x" => part.size[0] = v,
                        "part-size-y" => part.size[1] = v,
                        "part-size-z" => part.size[2] = v,
                        "part-x" => part.position[0] = v,
                        "part-y" => part.position[1] = v,
                        "part-z" => part.position[2] = v,
                        "part-yaw" => part.rotation_y_degrees = v,
                        "part-radius" => part.radius = v,
                        "part-roughness" => part.roughness = v as f32,
                        "part-metallic" => part.metallic = v as f32,
                        "part-r" => part.color[0] = v as f32,
                        "part-g" => part.color[1] = v as f32,
                        "part-b" => part.color[2] = v as f32,
                        _ => return false,
                    }
                }
            }
            if let Err(e) = recipe.validate() {
                self.status(e);
                self.sync_recipe_controls();
                return true;
            }
            recipe.preset = None;
            self.stage.stage_recipe = Some(recipe);
        } else if name.starts_with("light-") || name == "studio-intensity" {
            let Some(mut recipe) =
                self.stage
                    .studio_recipe
                    .clone()
                    .or_else(|| match self.stage.lighting {
                        LightingPreset::Preset(p) => Some(StudioRecipe::from_preset(p)),
                        _ => None,
                    })
            else {
                return false;
            };
            if name == "studio-intensity" {
                recipe.intensity = v as f32;
            } else {
                let Some(light) = recipe.lights.get_mut(self.selected_light) else {
                    return false;
                };
                let (position, radiance, size) = match light {
                    StudioLight::Rectangle {
                        position,
                        radiance,
                        size,
                        ..
                    } => (position, radiance, Some(size)),
                    StudioLight::Directional {
                        direction,
                        radiance,
                    } => (direction, radiance, None),
                };
                match name {
                    "light-x" => position[0] = v,
                    "light-y" => position[1] = v,
                    "light-z" => position[2] = v,
                    "light-r" => radiance[0] = v as f32,
                    "light-g" => radiance[1] = v as f32,
                    "light-b" => radiance[2] = v as f32,
                    "light-width" => {
                        if let Some(size) = size {
                            size[0] = v;
                        } else {
                            return false;
                        }
                    }
                    "light-height" => {
                        if let Some(size) = size {
                            size[1] = v;
                        } else {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            if let Err(e) = recipe.validate() {
                self.status(e);
                self.sync_recipe_controls();
                return true;
            }
            recipe.preset = None;
            self.stage.studio_recipe = Some(recipe);
        } else {
            return false;
        }
        self.sync_recipe_controls();
        self.reload_scene();
        true
    }
    pub(super) fn change_recipe_bool(&mut self, name: &str, enabled: bool) -> bool {
        if matches!(
            name,
            "stage-enabled" | "stage-fit" | "part-visible" | "part-locked"
        ) {
            let Some(mut r) = self
                .stage
                .stage_recipe
                .clone()
                .or_else(|| match self.stage.stage {
                    StageKind::Preset(p) => Some(StageRecipe::from_preset(p)),
                    _ => None,
                })
            else {
                return false;
            };
            match name {
                "stage-enabled" => r.enabled = enabled,
                "stage-fit" => r.fit_model = enabled,
                "part-visible" => {
                    if let Some(p) = r.parts.get_mut(self.selected_part) {
                        p.visible = enabled;
                    }
                }
                "part-locked" => {
                    if let Some(p) = r.parts.get_mut(self.selected_part) {
                        p.locked = enabled;
                        if let Some(applied) = &mut self.applied_choices {
                            retain_confirmed_lock(
                                &mut applied.stage,
                                self.stage.stage,
                                self.selected_part,
                                p.kind,
                                enabled,
                            );
                        }
                    }
                }
                _ => unreachable!(),
            }
            r.preset = None;
            self.stage.stage_recipe = Some(r);
        } else if matches!(name, "studio-enabled" | "source-lights") {
            let Some(mut r) =
                self.stage
                    .studio_recipe
                    .clone()
                    .or_else(|| match self.stage.lighting {
                        LightingPreset::Preset(p) => Some(StudioRecipe::from_preset(p)),
                        _ => None,
                    })
            else {
                return false;
            };
            if name == "studio-enabled" {
                r.enabled = enabled;
            } else {
                r.include_source_lights = enabled;
            }
            r.preset = None;
            self.stage.studio_recipe = Some(r);
        } else {
            return false;
        }
        self.sync_recipe_controls();
        if name != "part-locked" {
            self.reload_scene();
        }
        true
    }
}

// Lock is confirmed view metadata with no geometry reload. Only this field is copied into
// the last successful rollback recipe; pending dimensions/materials must never become applied.
fn retain_confirmed_lock(
    applied: &mut StageOptions,
    kind: StageKind,
    index: usize,
    part_kind: cell_3d::render_recipe::StagePartKind,
    locked: bool,
) {
    if applied.stage != kind {
        return;
    }
    let Some(mut recipe) = applied
        .stage_recipe
        .clone()
        .or_else(|| match applied.stage {
            StageKind::Preset(p) => Some(StageRecipe::from_preset(p)),
            _ => None,
        })
    else {
        return;
    };
    let Some(part) = recipe.parts.get_mut(index).filter(|p| p.kind == part_kind) else {
        return;
    };
    part.locked = locked;
    recipe.preset = None;
    applied.stage_recipe = Some(recipe);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmed_lock_survives_rollback_without_publishing_pending_geometry() {
        let kind = StageKind::Preset(cell_3d::render_recipe::StagePreset::RoundPedestal);
        let mut applied = StageOptions {
            stage: kind,
            ..Default::default()
        };
        retain_confirmed_lock(
            &mut applied,
            kind,
            0,
            cell_3d::render_recipe::StagePartKind::RoundPedestal,
            true,
        );
        let r = applied.stage_recipe.as_ref().unwrap();
        assert!(r.parts[0].locked);
        assert_eq!(r.parts[0].size, [1.5, 0.12, 1.5]);
        retain_confirmed_lock(
            &mut applied,
            kind,
            0,
            cell_3d::render_recipe::StagePartKind::RoundPedestal,
            false,
        );
        assert!(!applied.stage_recipe.unwrap().parts[0].locked);
    }
    #[test]
    fn three_inspector_pages_construct_with_retained_recipe_controls() {
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories).unwrap();
        let ui = DeclarativeUi::new_with_theme(
            include_str!("../../ui/lab.eui.xml"),
            include_str!("../../ui/lab.eui.css"),
            &factories,
            BTreeMap::new(),
            ThemeDefinition::dark().resolve().unwrap(),
            FontAtlas::default(),
        )
        .unwrap();
        for id in [
            "inspector-tabs",
            "viewport",
            "stage",
            "stage-part",
            "part-locked",
            "studio-light",
            "source-lights",
            "light-height",
            "samples",
            "buffer-abi",
            "model",
            "environment-map",
        ] {
            assert!(ui.output().id(id).is_some(), "{id}");
        }
    }
}
